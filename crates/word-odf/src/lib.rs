use jiff::{civil::Date, tz::Offset, Timestamp};
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, QName, ResolveResult};
use quick_xml::{NsReader, Reader, XmlVersion};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::io::{Cursor, Read, Write};
use thiserror::Error;
use word_core::{
    jpeg_dimensions, normalize_comment_author, sanitize_table_cell_background_color,
    sanitize_table_column_widths, scaled_image_extents_emu, validate_comment_body,
    validate_comment_id, validate_note_body, validate_note_id, validate_note_label,
    validate_note_reference, validate_tracked_change_id, AssetRef, Block, CommentThread, Document,
    DocumentWarning, Heading, ImageAlignment, ImageBlock, ImagePresentation, Inline, InlineMark,
    InlineNoteReference, InlineStyle, ListBlock, ListDefinition, ListItem, Note, NoteKind,
    PageField, PageRegion, PageRegionBlock, PageRegionKind, PageRegionParagraph, PageRegions,
    PageSetup, Paragraph, ParagraphAlignment, ParagraphFormat, Section, Style, StyleId, StyleKind,
    Table, TableCell, TableCellBorder, TableCellPresentation, TableOfContents,
    TableOfContentsEntry, TableRow, TrackChangesState, TrackedChange, TrackedChangeKind,
    MAX_TABLE_WIDTH_COLUMNS,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

mod image_styles;
use image_styles::{ImageStyles, CAPTION_STYLES};

mod page_layout;
mod revisions;
mod table_widths;
mod text_styles;
mod toc;

const ODT_MIME_TYPE: &str = "application/vnd.oasis.opendocument.text";
const TEXT_STYLE_PREFIX: &str = "900w";
const PARAGRAPH_STYLE_PREFIX: &str = "900wp";
const ORDERED_LIST_STYLE: &str = "900w-ordered";
const UNORDERED_LIST_STYLE: &str = "900w-unordered";
const MAX_LIST_LEVEL: u8 = 8;
const IMAGE_PARAGRAPH_STYLE: &str = "900w-image";
const MAX_WRITER_IMAGE_CAPTION_BYTES: usize = 16 * 1024;
const IMAGE_TEXT_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:text:1.0");
const DRAW_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0");
const SVG_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0");
const XLINK_NAMESPACE: Namespace<'static> = Namespace(b"http://www.w3.org/1999/xlink");
const IMAGE_ALIGNMENT_STYLES: [(ImageAlignment, ParagraphAlignment, &str); 3] = [
    (
        ImageAlignment::Left,
        ParagraphAlignment::Left,
        "900w-image-left",
    ),
    (
        ImageAlignment::Center,
        ParagraphAlignment::Center,
        "900w-image-center",
    ),
    (
        ImageAlignment::Right,
        ParagraphAlignment::Right,
        "900w-image-right",
    ),
];
type ImagePixelDimensions<'a> = BTreeMap<&'a str, (u32, u32)>;
struct DateStyle {
    field: PageField,
    name: &'static str,
    components: [&'static str; 3],
    separator: char,
    width: &'static str,
}

const DATE_STYLES: [DateStyle; 4] = [
    DateStyle {
        field: PageField::DateMdyShort,
        name: "900w-date-mdy-short",
        components: ["month", "day", "year"],
        separator: '/',
        width: "short",
    },
    DateStyle {
        field: PageField::DateMdy,
        name: "900w-date-mdy",
        components: ["month", "day", "year"],
        separator: '/',
        width: "long",
    },
    DateStyle {
        field: PageField::DateDmy,
        name: "900w-date-dmy",
        components: ["day", "month", "year"],
        separator: '/',
        width: "long",
    },
    DateStyle {
        field: PageField::DateIso,
        name: "900w-date-iso",
        components: ["year", "month", "day"],
        separator: '-',
        width: "long",
    },
];
const OFFICE_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:office:1.0");
const STYLE_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:style:1.0");
const NUMBER_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0");

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
enum DateStyleMatch {
    #[default]
    Missing,
    Native,
    Conflict,
}

enum NumericStyleName {
    Native(usize),
    Writer(u32),
}

const MAX_WRITER_DATE_STYLE_NAMES: usize = 256;

#[derive(Debug, Default)]
struct DateStyleMatches {
    native: [DateStyleMatch; DATE_STYLES.len()],
    writer: BTreeMap<u32, Option<PageField>>,
    writer_definition_ends: BTreeSet<u64>,
    writer_overflow: bool,
}

impl DateStyleMatches {
    fn insert_writer(&mut self, id: u32, field: Option<PageField>) {
        if let Some(previous) = self.writer.get_mut(&id) {
            *previous = None;
        } else if self.writer.len() < MAX_WRITER_DATE_STYLE_NAMES {
            self.writer.insert(id, field);
        } else {
            self.writer_overflow = true;
        }
    }

    fn inherit_writer(&mut self, other: &Self) {
        self.writer_overflow |= other.writer_overflow;
        for (&id, &field) in &other.writer {
            self.insert_writer(id, field);
        }
    }

    fn field(&self, name: &str) -> Option<PageField> {
        if let Some(slot) = DATE_STYLES.iter().position(|style| style.name == name) {
            return (self.native[slot] == DateStyleMatch::Native)
                .then_some(DATE_STYLES[slot].field);
        }
        if self.writer_overflow {
            return None;
        }
        self.writer
            .get(&writer_date_style_id(name)?)
            .copied()
            .flatten()
    }
}
const TOC_PARAGRAPH_STYLE: &str = "900w-toc";
const PAGE_BREAK_PARAGRAPH_STYLE: &str = "Word900PageBreak";
const BLANK_START_STYLE: &str = "Word900BlankStart";
const MAX_PAGE_BREAK_STYLE_CHAIN: usize = 16;
const PAGE_LAYOUT_STYLE: &str = "900w-page-layout";
const MASTER_PAGE_STYLE: &str = "Standard";
const MAX_IMAGE_DIMENSION: u32 = 16384;
const MAX_IMAGE_PIXELS: u64 = 64_000_000;
const MAX_BOOKMARK_ID_BYTES: usize = 64;
// For generated compact JSON, an allowed label character takes at most four
// UTF-8 bytes and the bookmark ID is ASCII. The XML attribute is decoded first.
const MAX_TOC_ENTRIES_JSON_BYTES: usize = 2 + word_core::MAX_TABLE_OF_CONTENTS_ENTRIES
    * (r#"{"level":0,"text":"","target_bookmark_id":""},"#.len()
        + word_core::MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS * 4
        + MAX_BOOKMARK_ID_BYTES);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackageLimits {
    pub max_package_size: u64,
    pub max_entries: usize,
    pub max_entry_size: u64,
    pub max_total_expanded_size: u64,
    pub max_path_depth: usize,
    pub max_xml_depth: usize,
    pub max_image_size: u64,
}

impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            max_package_size: 64 * 1024 * 1024,
            max_entries: 256,
            max_entry_size: 8 * 1024 * 1024,
            max_total_expanded_size: 32 * 1024 * 1024,
            max_path_depth: 8,
            max_xml_depth: 128,
            max_image_size: 8 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Error)]
pub enum OdtError {
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("package has too many entries: {count}")]
    TooManyEntries { count: usize },
    #[error("entry is too large: {name}")]
    EntryTooLarge { name: String },
    #[error("package is too large")]
    PackageTooLarge,
    #[error("package path is too deep: {name}")]
    PathTooDeep { name: String },
    #[error("image entry is too large: {name}")]
    ImageTooLarge { name: String },
    #[error("unsupported or unsafe image type: {name}")]
    UnsupportedImageType { name: String },
    #[error("package expanded size is too large")]
    ExpandedSizeTooLarge,
    #[error("unsafe package path: {name}")]
    UnsafePath { name: String },
    #[error("package directory contains data: {name}")]
    NonEmptyDirectory { name: String },
    #[error("symlink package entry is not allowed: {name}")]
    SymlinkEntry { name: String },
    #[error("encrypted package entry is not allowed: {name}")]
    EncryptedEntry { name: String },
    #[error("unexpected executable package entry: {name}")]
    ExecutableEntry { name: String },
    #[error("missing ODT content.xml")]
    MissingContent,
    #[error("invalid ODT mimetype")]
    InvalidMimeType,
    #[error("missing image asset: {asset_id}")]
    MissingAsset { asset_id: String },
    #[error("unsafe image asset name: {asset_id}")]
    UnsafeAssetName { asset_id: String },
    #[error("document contains imported read-only header or footer content")]
    ReadOnlyPageRegion,
    #[error("document contains a tracked change that cannot be represented safely in ODT")]
    UnsupportedTrackedChange,
    #[error("xml error in {name}: {message}")]
    Xml { name: String, message: String },
    #[error("xml depth exceeds limit in {name}")]
    XmlTooDeep { name: String },
    #[error("xml entity declarations are not allowed in {name}")]
    XmlEntityDeclaration { name: String },
}

#[derive(Debug, Clone)]
struct AssetPayload {
    id: String,
    media_type: String,
    bytes: Vec<u8>,
    dimensions: Option<(u32, u32)>,
}

pub fn write_odt_bytes(document: &Document) -> Result<Vec<u8>, OdtError> {
    write_odt_bytes_with_limits(document, PackageLimits::default())
}

pub fn write_odt_bytes_with_limits(
    document: &Document,
    limits: PackageLimits,
) -> Result<Vec<u8>, OdtError> {
    if document
        .sections
        .iter()
        .any(|section| section.page_regions.has_read_only_content())
    {
        return Err(OdtError::ReadOnlyPageRegion);
    }
    if document.sections.iter().any(|section| {
        let regions = &section.page_regions;
        [
            &regions.header,
            &regions.footer,
            &regions.first_header,
            &regions.first_footer,
            &regions.even_header,
            &regions.even_footer,
        ]
        .into_iter()
        .any(|region| {
            region.blocks.iter().any(|block| {
                let PageRegionBlock::Paragraph(paragraph) = block;
                paragraph
                    .inlines
                    .iter()
                    .any(|inline| inline.tracked_change.is_some())
            })
        })
    }) {
        return Err(OdtError::UnsupportedTrackedChange);
    }

    let assets = image_assets_in_document(document)?;
    validate_entry_count(5 + assets.len(), limits)?;
    let mut expanded_size = 0;
    let mut pictures = Vec::with_capacity(assets.len());
    let mut image_dimensions = BTreeMap::new();
    for asset in assets {
        let path = asset_package_path(asset)?;
        account_entry_size(&path, asset.bytes.len() as u64, &mut expanded_size, limits)?;
        if let Some(dimensions) = validate_image_asset(asset)? {
            image_dimensions.insert(asset.id.as_str(), dimensions);
        }
        pictures.push((path, asset));
    }

    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);

    account_entry_size(
        "mimetype",
        ODT_MIME_TYPE.len() as u64,
        &mut expanded_size,
        limits,
    )?;
    writer.start_file(
        "mimetype",
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )?;
    writer.write_all(ODT_MIME_TYPE.as_bytes())?;

    let mut write_xml = |name, xml: String| -> Result<(), OdtError> {
        account_entry_size(name, xml.len() as u64, &mut expanded_size, limits)?;
        validate_xml_preflight(name, &xml, limits)?;
        writer.start_file(name, deflated_options())?;
        writer.write_all(xml.as_bytes())?;
        Ok(())
    };
    write_xml(
        "content.xml",
        render_content_xml(document, &image_dimensions)?,
    )?;
    write_xml("meta.xml", render_meta_xml(document))?;
    write_xml("styles.xml", render_styles_xml(document))?;
    write_xml("META-INF/manifest.xml", render_manifest_xml(&pictures))?;

    let compressed = deflated_options();
    for (path, asset) in pictures {
        writer.start_file(path, compressed)?;
        writer.write_all(&asset.bytes)?;
    }

    let bytes = writer.finish()?.into_inner();
    validate_package_size(&bytes, limits)?;
    Ok(bytes)
}

fn deflated_options() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)
}

pub fn read_odt_bytes(bytes: &[u8]) -> Result<Document, OdtError> {
    read_odt_bytes_with_limits(bytes, PackageLimits::default())
}

pub fn read_odt_bytes_with_limits(
    bytes: &[u8],
    limits: PackageLimits,
) -> Result<Document, OdtError> {
    validate_odt_package(bytes, limits)?;

    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)?;
    let mut content = String::new();
    let mut meta = String::new();
    let mut styles = String::new();
    let mut asset_payloads = BTreeMap::new();
    let mut expanded_size = 0_u64;

    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name()?.into_owned();
        let entry_byte_limit = if name.starts_with("Pictures/") {
            limits.max_image_size
        } else {
            limits.max_entry_size
        };
        let entry_len: u64;
        match name.as_str() {
            "content.xml" => {
                content = read_entry_string(&mut file, entry_byte_limit, &name)?;
                entry_len = content.len() as u64;
            }
            "meta.xml" => {
                meta = read_entry_string(&mut file, entry_byte_limit, &name)?;
                entry_len = meta.len() as u64;
            }
            "styles.xml" => {
                styles = read_entry_string(&mut file, entry_byte_limit, &name)?;
                entry_len = styles.len() as u64;
            }
            _ if name.starts_with("Pictures/") => {
                let bytes = read_entry_bytes(&mut file, entry_byte_limit, &name)?;
                entry_len = bytes.len() as u64;
                let (media_type, dimensions) = validated_image_type_and_size(&bytes)
                    .ok_or_else(|| OdtError::UnsupportedImageType { name: name.clone() })?;
                let id = generic_imported_image_id(asset_payloads.len() + 1, media_type);
                asset_payloads.insert(
                    name.clone(),
                    AssetPayload {
                        id,
                        media_type: media_type.to_string(),
                        bytes,
                        dimensions,
                    },
                );
            }
            _ => {
                entry_len = 0;
            }
        }
        expanded_size = expanded_size.saturating_add(entry_len);
        if expanded_size > limits.max_total_expanded_size {
            return Err(OdtError::ExpandedSizeTooLarge);
        }
    }

    if content.is_empty() {
        return Err(OdtError::MissingContent);
    }

    let mut hidden_styles = BTreeSet::new();
    collect_hidden_character_styles(&styles, "styles.xml", &mut hidden_styles)?;
    collect_hidden_character_styles(&content, "content.xml", &mut hidden_styles)?;
    let content = omit_hidden_spans(&content, "content.xml", &hidden_styles)?;
    let styles = omit_hidden_spans(&styles, "styles.xml", &hidden_styles)?;

    let (title, legacy_soft_page_breaks) = extract_odt_metadata(&meta)?;
    let mut page_break_styles = BTreeMap::new();
    collect_page_break_styles(&styles, "styles.xml", &mut page_break_styles)?;
    collect_page_break_styles(&content, "content.xml", &mut page_break_styles)?;
    let shared_date_styles = scan_date_styles(&styles, "styles.xml")?;
    let mut image_styles = ImageStyles::default();
    if !asset_payloads.is_empty() {
        image_styles.collect(&styles, "styles.xml")?;
        image_styles.collect(&content, "content.xml")?;
    }
    let table_column_styles = table_widths::ColumnStyles::read(&content, &styles)?;
    let text_styles = text_styles::TextStyles::read(&content, &styles)?;
    let mut document = parse_content_xml(
        &content,
        &asset_payloads,
        page_break_styles,
        legacy_soft_page_breaks,
        &shared_date_styles,
        ContentStyleIndexes {
            image_styles,
            table_column_styles,
            text_styles,
        },
    )?;
    if let Some(title) = title {
        document.meta.title = title;
    }
    if !styles.is_empty() {
        let parsed_regions = parse_page_regions_xml(&styles, shared_date_styles)?;
        if let Some(name) = parsed_regions.layout_name.as_deref() {
            page_layout::restore_master_layout(&styles, name, &mut document)?;
        }
        if let Some(section) = document.sections.first_mut() {
            section.page_regions = parsed_regions.regions;
        }
        document.warnings.extend(parsed_regions.warnings);
    }
    if matches!(content, Cow::Owned(_)) || matches!(styles, Cow::Owned(_)) {
        document.warnings.push(DocumentWarning {
            code: "odt_hidden_text_omitted".to_owned(),
            message: "Text with a hidden ODT character style was omitted during import".to_owned(),
        });
    }
    Ok(document)
}

fn collect_hidden_character_styles(
    xml: &str,
    part: &str,
    hidden: &mut BTreeSet<String>,
) -> Result<(), OdtError> {
    const MAX_HIDDEN_STYLES: usize = 4096;
    const MAX_STYLE_NAME_BYTES: usize = 256;
    if !xml.contains("display") {
        return Ok(());
    }
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0_usize;
    let mut style_container = false;
    let mut character_style = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|error| xml_error(part, error))?;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let resolver = reader.resolver();
                let (namespace, name) = resolver.resolve_element(tag.name());
                let start = matches!(event, Event::Start(_));
                if depth == 1 {
                    if namespace == ResolveResult::Bound(OFFICE_NAMESPACE)
                        && matches!(name.as_ref(), b"body" | b"master-styles")
                    {
                        return Ok(());
                    }
                    style_container = start
                        && namespace == ResolveResult::Bound(OFFICE_NAMESPACE)
                        && matches!(name.as_ref(), b"styles" | b"automatic-styles");
                } else if depth == 2 && style_container {
                    character_style = if start
                        && namespace == ResolveResult::Bound(STYLE_NAMESPACE)
                        && name.as_ref() == b"style"
                        && style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"family")?
                            .as_deref()
                            == Some("text")
                    {
                        style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"name")?
                    } else {
                        None
                    };
                } else if depth == 3
                    && style_container
                    && namespace == ResolveResult::Bound(STYLE_NAMESPACE)
                    && name.as_ref() == b"text-properties"
                {
                    if let Some(style) = &character_style {
                        if style_xml_attribute(tag, resolver, IMAGE_TEXT_NAMESPACE, b"display")?
                            .as_deref()
                            == Some("none")
                        {
                            if style.len() > MAX_STYLE_NAME_BYTES
                                || (hidden.len() == MAX_HIDDEN_STYLES && !hidden.contains(style))
                            {
                                return Err(xml_error(
                                    part,
                                    "Unsupported hidden ODT character styles",
                                ));
                            }
                            hidden.insert(style.clone());
                        }
                    }
                }
                depth += usize::from(start);
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

fn omit_hidden_spans<'a>(
    xml: &'a str,
    part: &str,
    hidden: &BTreeSet<String>,
) -> Result<Cow<'a, str>, OdtError> {
    if hidden.is_empty() {
        return Ok(Cow::Borrowed(xml));
    }
    // Filter before scanning revision and annotation ranges, so their markers
    // and body text cannot be reattached outside the omitted subtree.
    let mut reader = NsReader::from_str(xml);
    let mut filtered: Option<String> = None;
    let mut copied_until = 0;
    loop {
        let offset = reader.buffer_position() as usize;
        match reader
            .read_event()
            .map_err(|error| xml_error(part, error))?
        {
            Event::Start(start) => {
                let resolver = reader.resolver();
                let (namespace, name) = resolver.resolve_element(start.name());
                if namespace == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE)
                    && name.as_ref() == b"span"
                    && style_xml_attribute(&start, resolver, IMAGE_TEXT_NAMESPACE, b"style-name")?
                        .as_deref()
                        .is_some_and(|style| hidden.contains(style))
                {
                    let output = filtered.get_or_insert_with(String::new);
                    output.push_str(&xml[copied_until..offset]);
                    // Retain a markup boundary between the two visible text runs.
                    output.push_str("<!-- -->");
                    reader
                        .read_to_end(start.name())
                        .map_err(|error| xml_error(part, error))?;
                    copied_until = reader.buffer_position() as usize;
                }
            }
            Event::Eof => {
                return Ok(match filtered {
                    Some(mut filtered) => {
                        filtered.push_str(&xml[copied_until..]);
                        Cow::Owned(filtered)
                    }
                    None => Cow::Borrowed(xml),
                });
            }
            _ => {}
        }
    }
}

fn read_entry_bytes(
    file: &mut zip::read::ZipFile<'_, impl Read>,
    max_bytes: u64,
    name: &str,
) -> Result<Vec<u8>, OdtError> {
    let mut buffer = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buffer)?;
    if buffer.len() as u64 > max_bytes {
        return Err(OdtError::EntryTooLarge {
            name: name.to_string(),
        });
    }
    Ok(buffer)
}

fn read_entry_string(
    file: &mut zip::read::ZipFile<'_, impl Read>,
    max_bytes: u64,
    name: &str,
) -> Result<String, OdtError> {
    let bytes = read_entry_bytes(file, max_bytes, name)?;
    String::from_utf8(bytes)
        .map_err(|err| OdtError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, err)))
}

pub fn validate_odt_package(bytes: &[u8], limits: PackageLimits) -> Result<(), OdtError> {
    validate_package_size(bytes, limits)?;

    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)?;
    let entry_count = archive.len();
    validate_entry_count(entry_count, limits)?;

    let mut expanded_size = 0_u64;
    let mut actual_expanded = 0_u64;
    let mut has_content = false;
    let mut has_valid_mimetype = false;

    for index in 0..entry_count {
        let mut file = archive.by_index(index)?;
        let name = file.name()?.into_owned();
        if file.is_dir() {
            let path = name.strip_suffix('/').unwrap_or(&name);
            validate_entry_path(path, limits)?;
            validate_entry_kind(&name)?;
            validate_entry_kind(path)?;
            validate_entry_mode(&file, &name)?;
            if index == 0 {
                return Err(OdtError::InvalidMimeType);
            }
            if file.size() != 0 {
                return Err(OdtError::NonEmptyDirectory { name });
            }
            read_entry_bytes(&mut file, 0, &name)?;
            continue;
        }
        account_entry_size(&name, file.size(), &mut expanded_size, limits)?;
        if index == 0 && name != "mimetype" {
            return Err(OdtError::InvalidMimeType);
        }
        validate_entry_mode(&file, &name)?;
        let entry_byte_limit = if name.starts_with("Pictures/") {
            limits.max_image_size
        } else {
            limits.max_entry_size
        };
        let entry_len: u64;
        match name.as_str() {
            "content.xml" => {
                has_content = true;
                let content = read_entry_string(&mut file, entry_byte_limit, &name)?;
                entry_len = content.len() as u64;
                validate_xml_preflight("content.xml", &content, limits)?;
            }
            "meta.xml" | "styles.xml" | "META-INF/manifest.xml" => {
                let content = read_entry_string(&mut file, entry_byte_limit, &name)?;
                entry_len = content.len() as u64;
                validate_xml_preflight(&name, &content, limits)?;
            }
            "mimetype" => {
                if index != 0 || file.compression() != CompressionMethod::Stored {
                    return Err(OdtError::InvalidMimeType);
                }
                let value = read_entry_string(&mut file, entry_byte_limit, &name)?;
                entry_len = value.len() as u64;
                if value != ODT_MIME_TYPE {
                    return Err(OdtError::InvalidMimeType);
                }
                has_valid_mimetype = true;
            }
            _ if name.starts_with("Pictures/") => {
                let bytes = read_entry_bytes(&mut file, entry_byte_limit, &name)?;
                entry_len = bytes.len() as u64;
                if validate_image_payload(&bytes).is_none() {
                    return Err(OdtError::UnsupportedImageType { name });
                }
            }
            _ => {
                entry_len = 0;
            }
        }
        actual_expanded = actual_expanded.saturating_add(entry_len);
        if actual_expanded > limits.max_total_expanded_size {
            return Err(OdtError::ExpandedSizeTooLarge);
        }
    }

    if !has_content {
        return Err(OdtError::MissingContent);
    }

    if !has_valid_mimetype {
        return Err(OdtError::InvalidMimeType);
    }

    Ok(())
}

fn validate_package_size(bytes: &[u8], limits: PackageLimits) -> Result<(), OdtError> {
    if bytes.len() as u64 > limits.max_package_size {
        return Err(OdtError::PackageTooLarge);
    }
    Ok(())
}

fn validate_entry_count(count: usize, limits: PackageLimits) -> Result<(), OdtError> {
    if count > limits.max_entries {
        return Err(OdtError::TooManyEntries { count });
    }
    Ok(())
}

fn account_entry_size(
    name: &str,
    size: u64,
    expanded_size: &mut u64,
    limits: PackageLimits,
) -> Result<(), OdtError> {
    validate_entry_path(name, limits)?;
    validate_entry_kind(name)?;
    if size > limits.max_entry_size {
        return Err(OdtError::EntryTooLarge { name: name.into() });
    }
    if name.starts_with("Pictures/") && size > limits.max_image_size {
        return Err(OdtError::ImageTooLarge { name: name.into() });
    }
    *expanded_size = expanded_size.saturating_add(size);
    if *expanded_size > limits.max_total_expanded_size {
        return Err(OdtError::ExpandedSizeTooLarge);
    }
    Ok(())
}

fn validate_entry_path(name: &str, limits: PackageLimits) -> Result<(), OdtError> {
    if name.starts_with('/')
        || name.starts_with('\\')
        || name.contains('\\')
        || name.split('/').any(|part| part == ".." || part.is_empty())
    {
        return Err(OdtError::UnsafePath {
            name: name.to_string(),
        });
    }
    if name.split('/').count() > limits.max_path_depth {
        return Err(OdtError::PathTooDeep {
            name: name.to_string(),
        });
    }
    Ok(())
}

fn validate_entry_mode(
    file: &zip::read::ZipFile<'_, impl Read>,
    name: &str,
) -> Result<(), OdtError> {
    const UNIX_FILE_TYPE_MASK: u32 = 0o170000;
    const UNIX_SYMLINK: u32 = 0o120000;

    if let Some(mode) = file.unix_mode() {
        if mode & UNIX_FILE_TYPE_MASK == UNIX_SYMLINK {
            return Err(OdtError::SymlinkEntry {
                name: name.to_string(),
            });
        }
    }
    if file.encrypted() {
        return Err(OdtError::EncryptedEntry {
            name: name.to_string(),
        });
    }
    Ok(())
}

fn validate_entry_kind(name: &str) -> Result<(), OdtError> {
    let lower = name.to_ascii_lowercase();
    let executable = lower.starts_with("scripts/")
        || lower.starts_with("basic/")
        || lower.ends_with(".exe")
        || lower.ends_with(".dll")
        || lower.ends_with(".dylib")
        || lower.ends_with(".so")
        || lower.ends_with(".js")
        || lower.ends_with(".sh")
        || lower.ends_with(".bat")
        || lower.ends_with(".cmd");

    if executable {
        return Err(OdtError::ExecutableEntry {
            name: name.to_string(),
        });
    }
    Ok(())
}

fn validate_xml_preflight(
    name: &str,
    content: &str,
    limits: PackageLimits,
) -> Result<(), OdtError> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(false);
    let mut depth = 0_usize;
    loop {
        match reader.read_event().map_err(|err| xml_error(name, err))? {
            Event::Start(_) => {
                depth += 1;
                if depth > limits.max_xml_depth {
                    return Err(OdtError::XmlTooDeep {
                        name: name.to_string(),
                    });
                }
            }
            Event::Empty(_) => {
                if depth + 1 > limits.max_xml_depth {
                    return Err(OdtError::XmlTooDeep {
                        name: name.to_string(),
                    });
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::DocType(_) => {
                return Err(OdtError::XmlEntityDeclaration {
                    name: name.to_string(),
                })
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(())
}

fn starts_with_page_break(document: &Document) -> bool {
    matches!(
        document
            .sections
            .iter()
            .find_map(|section| section.blocks.first()),
        Some(Block::PageBreak)
    )
}

fn render_content_xml(
    document: &Document,
    image_dimensions: &ImagePixelDimensions<'_>,
) -> Result<String, OdtError> {
    document
        .validate_tracked_paragraph_boundaries()
        .map_err(|_| OdtError::UnsupportedTrackedChange)?;
    match render_content_xml_with_revisions(document, image_dimensions, true) {
        Err(OdtError::UnsupportedTrackedChange) => {
            render_content_xml_with_revisions(document, image_dimensions, false)
        }
        rendered => rendered,
    }
}

fn render_content_xml_with_revisions(
    document: &Document,
    image_dimensions: &ImagePixelDimensions<'_>,
    standard_revisions: bool,
) -> Result<String, OdtError> {
    let mut body = String::new();
    let mut revisions = revisions::Writer::new(standard_revisions);
    // Writer ignores break-before on the document's first paragraph. Give
    // the initial blank page a paragraph of its own to keep page parity.
    if starts_with_page_break(document) {
        body.push_str(&format!(
            "<text:p text:style-name=\"{BLANK_START_STYLE}\"/>"
        ));
    }
    let live_toc = toc::live_export(document);
    for section in &document.sections {
        for (index, block) in section.blocks.iter().enumerate() {
            match (block, live_toc) {
                (Block::TableOfContents(table_of_contents), Some((live_index, mode)))
                    if live_index == index =>
                {
                    toc::render(table_of_contents, mode, &mut body);
                }
                _ => render_block(block, document, image_dimensions, &mut revisions, &mut body)?,
            }
        }
    }

    let automatic_styles = render_automatic_styles(document);
    let revision_declarations = revisions.render(document.track_changes.recording);
    let legacy_recording = if !standard_revisions && document.track_changes.recording {
        r#" word900:track-changes-recording="true""#
    } else {
        ""
    };
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <office:document-content \
         xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
         xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
         xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" \
         xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
         xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:word900=\"urn:900labs:900word:metadata\" \
         office:version=\"1.3\">\
         {automatic_styles}<office:body><office:text{legacy_recording}>{revision_declarations}{body}</office:text></office:body>\
         </office:document-content>",
    ))
}

fn render_automatic_styles(document: &Document) -> String {
    let mut output = String::from("<office:automatic-styles>");
    let default_page = PageSetup::default();
    let page = document
        .sections
        .first()
        .map(|section| &section.page)
        .unwrap_or(&default_page);
    output.push_str(&render_page_layout_style(page));
    render_date_styles(&mut output);
    render_list_style(UNORDERED_LIST_STYLE, false, &mut output);
    render_list_style(ORDERED_LIST_STYLE, true, &mut output);
    output.push_str("<style:style style:name=\"900w-toc\" style:family=\"paragraph\"/>");

    for style in document.styles.values() {
        if style.kind == StyleKind::Paragraph
            && safe_style_name(style.id.as_str())
            && !is_image_paragraph_style(style.id.as_str())
            && !matches!(
                style.id.as_str(),
                PAGE_BREAK_PARAGRAPH_STYLE | BLANK_START_STYLE
            )
        {
            output.push_str(&render_paragraph_style(
                style.id.as_str(),
                Some(&style.name),
                style.properties.paragraph.as_ref(),
            ));
        }
    }

    for (style_name, format) in collect_paragraph_direct_styles(document) {
        output.push_str(&render_paragraph_style(&style_name, None, Some(&format)));
    }

    for name in collect_text_style_names(document) {
        output.push_str(&render_text_style(&name));
    }

    let mut column_widths = BTreeSet::new();
    for section in &document.sections {
        collect_table_width_styles(&section.blocks, &mut column_widths);
    }
    for width in column_widths {
        output.push_str(&format!(
            "<style:style style:name=\"900w-column-{width}\" style:family=\"table-column\">\
             <style:table-column-properties style:rel-column-width=\"{width}*\"/>\
             </style:style>"
        ));
    }
    output.push_str("</office:automatic-styles>");
    output
}

fn render_page_break_style() -> String {
    format!(
        "<style:style style:name=\"{PAGE_BREAK_PARAGRAPH_STYLE}\" style:family=\"paragraph\">\
         <style:paragraph-properties fo:break-before=\"page\" fo:line-height=\"1pt\" \
         fo:margin-top=\"0cm\" fo:margin-bottom=\"0cm\"/></style:style>"
    )
}

fn render_paragraph_style(
    name: &str,
    display_name: Option<&str>,
    format: Option<&ParagraphFormat>,
) -> String {
    let display = display_name
        .map(|value| format!(" style:display-name=\"{}\"", escape_xml(value)))
        .unwrap_or_default();
    let properties = format
        .map(render_paragraph_properties)
        .unwrap_or_else(|| "<style:paragraph-properties/>".to_string());
    format!(
        "<style:style style:name=\"{}\"{display} style:family=\"paragraph\">{properties}</style:style>",
        escape_xml(name)
    )
}

fn render_paragraph_properties(format: &ParagraphFormat) -> String {
    let mut attrs = String::new();
    if let Some(alignment) = format.alignment {
        let value = match alignment {
            ParagraphAlignment::Left => "left",
            ParagraphAlignment::Center => "center",
            ParagraphAlignment::Right => "right",
            ParagraphAlignment::Justify => "justify",
        };
        attrs.push_str(&format!(" fo:text-align=\"{value}\""));
    }
    if let Some(line_spacing) = format.line_spacing_per_mille {
        attrs.push_str(&format!(" fo:line-height=\"{}%\"", line_spacing / 10));
    }
    if let Some(spacing_before) = format.spacing_before_mm {
        attrs.push_str(&format!(" fo:margin-top=\"{spacing_before}mm\""));
    }
    if let Some(spacing_after) = format.spacing_after_mm {
        attrs.push_str(&format!(" fo:margin-bottom=\"{spacing_after}mm\""));
    }
    if let Some(indent_start) = format.indent_start_mm {
        attrs.push_str(&format!(" fo:margin-left=\"{indent_start}mm\""));
    }
    if let Some(indent_end) = format.indent_end_mm {
        attrs.push_str(&format!(" fo:margin-right=\"{indent_end}mm\""));
    }
    if let Some(first_line_indent) = format.first_line_indent_mm {
        attrs.push_str(&format!(" fo:text-indent=\"{first_line_indent}mm\""));
    }
    format!("<style:paragraph-properties{attrs}/>")
}

fn render_page_layout_style(page: &PageSetup) -> String {
    format!(
        "<style:page-layout style:name=\"{PAGE_LAYOUT_STYLE}\">\
         <style:page-layout-properties \
         fo:page-width=\"{}mm\" \
         fo:page-height=\"{}mm\" \
         fo:margin-top=\"{}mm\" \
         fo:margin-right=\"{}mm\" \
         fo:margin-bottom=\"{}mm\" \
         fo:margin-left=\"{}mm\"/>\
         </style:page-layout>",
        page.width_mm,
        page.height_mm,
        page.margin_top_mm,
        page.margin_right_mm,
        page.margin_bottom_mm,
        page.margin_left_mm
    )
}

fn render_text_style(name: &str) -> String {
    let marks = marks_from_text_style(name);
    let inline_style = inline_style_from_text_style(name);
    let mut properties = String::new();
    if marks.contains(&InlineMark::Bold) {
        properties.push_str(" fo:font-weight=\"bold\"");
    }
    if marks.contains(&InlineMark::Italic) {
        properties.push_str(" fo:font-style=\"italic\"");
    }
    if marks.contains(&InlineMark::Underline) {
        properties
            .push_str(" style:text-underline-style=\"solid\" style:text-underline-type=\"single\"");
    }
    if marks.contains(&InlineMark::Strikethrough) {
        properties.push_str(" style:text-line-through-style=\"solid\"");
    }
    if marks.contains(&InlineMark::Superscript) {
        properties.push_str(" style:text-position=\"super 58%\"");
    }
    if marks.contains(&InlineMark::Subscript) {
        properties.push_str(" style:text-position=\"sub 58%\"");
    }
    if let Some(font_family) = inline_style.font_family.as_deref() {
        properties.push_str(&format!(" fo:font-family=\"{}\"", escape_xml(font_family)));
    }
    if let Some(font_size) = inline_style.font_size_pt {
        properties.push_str(&format!(" fo:font-size=\"{font_size}pt\""));
    }
    if let Some(text_color) = inline_style.text_color.as_deref() {
        properties.push_str(&format!(" fo:color=\"{}\"", escape_xml(text_color)));
    }
    if let Some(highlight_color) = inline_style.highlight_color.as_deref() {
        properties.push_str(&format!(
            " fo:background-color=\"{}\"",
            escape_xml(highlight_color)
        ));
    }

    format!(
        "<style:style style:name=\"{}\" style:family=\"text\"><style:text-properties{properties}/></style:style>",
        escape_xml(name)
    )
}

fn render_block(
    block: &Block,
    document: &Document,
    image_dimensions: &ImagePixelDimensions<'_>,
    revisions: &mut revisions::Writer,
    output: &mut String,
) -> Result<(), OdtError> {
    match block {
        Block::Paragraph(paragraph) => {
            let (boundary_attrs, inlines) =
                revisions::render_boundaries(&paragraph.inlines, revisions.standard)?;
            let style_name = if paragraph.format.is_default() {
                match paragraph.style.as_str() {
                    PAGE_BREAK_PARAGRAPH_STYLE | BLANK_START_STYLE => "body".to_string(),
                    style => style.to_string(),
                }
            } else {
                paragraph_style_name(paragraph.style.as_str(), &paragraph.format)
            };
            output.push_str(&format!(
                "<text:p text:style-name=\"{}\"{boundary_attrs}>",
                escape_xml(&style_name),
            ));
            render_bookmark(paragraph.bookmark_id.as_deref(), output);
            render_inlines(
                inlines,
                Some(document),
                document.meta.modified_date(),
                Some(revisions),
                output,
            )?;
            output.push_str("</text:p>");
        }
        Block::Heading(heading) => {
            output.push_str(&format!(
                "<text:h text:outline-level=\"{}\">",
                heading.level.clamp(1, 6),
            ));
            render_bookmark(heading.bookmark_id.as_deref(), output);
            render_inlines(
                &heading.inlines,
                Some(document),
                document.meta.modified_date(),
                Some(revisions),
                output,
            )?;
            output.push_str("</text:h>");
        }
        Block::TableOfContents(table_of_contents) => {
            render_table_of_contents(table_of_contents, output);
        }
        Block::List(list) => render_list(list, document, image_dimensions, revisions, output)?,
        Block::Table(table) => render_table(table, document, image_dimensions, revisions, output)?,
        Block::Image(image) => render_image(
            image,
            document,
            image_dimensions.get(image.asset_id.as_str()).copied(),
            output,
        )?,
        Block::PageBreak => {
            output.push_str(&format!(
                "<text:p text:style-name=\"{PAGE_BREAK_PARAGRAPH_STYLE}\"/>"
            ));
        }
    }
    Ok(())
}

fn render_table_of_contents(table_of_contents: &TableOfContents, output: &mut String) {
    let entries_json =
        serde_json::to_string(&table_of_contents.entries).unwrap_or_else(|_| "[]".to_string());
    let title = if table_of_contents.title.trim().is_empty() {
        "Contents"
    } else {
        table_of_contents.title.trim()
    };
    output.push_str(&format!(
        "<text:p text:style-name=\"{TOC_PARAGRAPH_STYLE}\" word900:block-type=\"table-of-contents\" word900:toc-title=\"{}\" word900:toc-entries=\"{}\">",
        escape_xml(title),
        escape_xml(&entries_json)
    ));
    output.push_str(&escape_xml(title));
    for entry in &table_of_contents.entries {
        let Some(target) = sanitize_bookmark_id(&entry.target_bookmark_id) else {
            continue;
        };
        output.push_str("<text:line-break/>");
        for _ in 1..entry.level.clamp(1, 3) {
            output.push_str("  ");
        }
        output.push_str(&format!(
            "<text:a xlink:href=\"#{}\">{}</text:a>",
            escape_xml(&target),
            escape_xml(&entry.text)
        ));
    }
    output.push_str("</text:p>");
}

fn render_list_style(name: &str, ordered: bool, output: &mut String) {
    let (element, marker) = if ordered {
        ("number", r#"style:num-format="1" style:num-suffix=".""#)
    } else {
        ("bullet", r#"text:bullet-char="&#8226;""#)
    };
    output.push_str(&format!("<text:list-style style:name=\"{name}\">"));
    for level in 1..=MAX_LIST_LEVEL {
        let indent_mm = level * 6;
        output.push_str(&format!(
            "<text:list-level-style-{element} text:level=\"{level}\" {marker}>\
             <style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\">\
             <style:list-level-label-alignment text:label-followed-by=\"listtab\" \
             text:list-tab-stop-position=\"{indent_mm}mm\" fo:margin-left=\"{indent_mm}mm\" \
             fo:text-indent=\"-6mm\"/>\
             </style:list-level-properties></text:list-level-style-{element}>",
        ));
    }
    output.push_str("</text:list-style>");
}

fn render_list(
    list: &ListBlock,
    document: &Document,
    image_dimensions: &ImagePixelDimensions<'_>,
    revisions: &mut revisions::Writer,
    output: &mut String,
) -> Result<(), OdtError> {
    let ordered = document
        .lists
        .get(&list.definition_id)
        .map(|definition| definition.ordered)
        .unwrap_or(false);
    let style_name = if ordered {
        ORDERED_LIST_STYLE
    } else {
        UNORDERED_LIST_STYLE
    };

    output.push_str(&format!(
        "<text:list text:style-name=\"{style_name}\" word900:flat-list=\"true\">"
    ));
    render_list_items(
        &mut list.items.iter().peekable(),
        1,
        1,
        document,
        image_dimensions,
        revisions,
        output,
    )?;
    output.push_str("</text:list>");
    Ok(())
}

fn render_list_items(
    items: &mut std::iter::Peekable<std::slice::Iter<'_, ListItem>>,
    min_level: u8,
    depth: u8,
    document: &Document,
    image_dimensions: &ImagePixelDimensions<'_>,
    revisions: &mut revisions::Writer,
    output: &mut String,
) -> Result<(), OdtError> {
    while let Some(item) = items.next_if(|item| item.level.clamp(1, MAX_LIST_LEVEL) >= min_level) {
        let level = item.level.clamp(1, MAX_LIST_LEVEL);
        if level == depth {
            output.push_str("<text:list-item>");
        } else {
            // A jump can be rendered under the nearest parent without creating empty list items.
            output.push_str(&format!("<text:list-item word900:list-level=\"{level}\">"));
        }
        for block in &item.blocks {
            render_block(block, document, image_dimensions, revisions, output)?;
        }
        if items
            .peek()
            .is_some_and(|next| next.level.clamp(1, MAX_LIST_LEVEL) > level)
        {
            output.push_str("<text:list word900:list-continuation=\"true\">");
            render_list_items(
                items,
                level + 1,
                depth + 1,
                document,
                image_dimensions,
                revisions,
                output,
            )?;
            output.push_str("</text:list>");
        }
        output.push_str("</text:list-item>");
    }
    Ok(())
}

fn render_table(
    table: &Table,
    document: &Document,
    image_dimensions: &ImagePixelDimensions<'_>,
    revisions: &mut revisions::Writer,
    output: &mut String,
) -> Result<(), OdtError> {
    let widths = table.sanitized_column_widths();
    output.push_str("<table:table");
    if let Some(widths) = &widths {
        output.push_str(&table_column_widths_attr(widths));
    }
    output.push('>');
    if let Some(widths) = &widths {
        for width in widths {
            output.push_str(&format!(
                "<table:table-column table:style-name=\"900w-column-{width}\"/>"
            ));
        }
    } else if let Some(count) = table
        .rows
        .iter()
        .map(|row| row.cells.len())
        .max()
        .filter(|count| *count > 0)
    {
        output.push_str(&format!(
            "<table:table-column table:number-columns-repeated=\"{count}\"/>"
        ));
    }
    for row in &table.rows {
        output.push_str("<table:table-row>");
        for cell in &row.cells {
            output.push_str("<table:table-cell");
            output.push_str(&table_cell_presentation_attrs(&cell.presentation));
            output.push('>');
            for block in &cell.blocks {
                render_block(block, document, image_dimensions, revisions, output)?;
            }
            output.push_str("</table:table-cell>");
        }
        output.push_str("</table:table-row>");
    }
    output.push_str("</table:table>");
    Ok(())
}

fn table_column_widths_attr(widths: &[u16]) -> String {
    let value = widths
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(" word900:column-widths=\"{}\"", escape_xml(&value))
}

fn collect_table_width_styles(blocks: &[Block], widths: &mut BTreeSet<u16>) {
    for block in blocks {
        match block {
            Block::Table(table) => {
                widths.extend(table.sanitized_column_widths().into_iter().flatten());
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_table_width_styles(&cell.blocks, widths);
                    }
                }
            }
            Block::List(list) => {
                for item in &list.items {
                    collect_table_width_styles(&item.blocks, widths);
                }
            }
            _ => {}
        }
    }
}

fn table_cell_presentation_attrs(presentation: &TableCellPresentation) -> String {
    if presentation.is_default() {
        return String::new();
    }

    let mut attrs = String::new();
    if let Some(background_color) = presentation
        .background_color
        .as_deref()
        .and_then(sanitize_table_cell_background_color)
    {
        attrs.push_str(" word900:cell-background-color=\"");
        attrs.push_str(&escape_xml(&background_color));
        attrs.push('"');
    }
    if let Some(alignment) = presentation.text_alignment {
        attrs.push_str(" word900:cell-text-align=\"");
        attrs.push_str(paragraph_alignment_name(alignment));
        attrs.push('"');
    }
    if presentation.border != TableCellBorder::Visible {
        attrs.push_str(" word900:cell-border=\"");
        attrs.push_str(table_cell_border_name(presentation.border));
        attrs.push('"');
    }
    attrs
}

fn paragraph_alignment_name(alignment: ParagraphAlignment) -> &'static str {
    match alignment {
        ParagraphAlignment::Left => "left",
        ParagraphAlignment::Center => "center",
        ParagraphAlignment::Right => "right",
        ParagraphAlignment::Justify => "justify",
    }
}

fn table_cell_border_name(border: TableCellBorder) -> &'static str {
    match border {
        TableCellBorder::Visible => "visible",
        TableCellBorder::Hidden => "hidden",
    }
}

fn render_image(
    image: &ImageBlock,
    document: &Document,
    dimensions: Option<(u32, u32)>,
    output: &mut String,
) -> Result<(), OdtError> {
    let asset = document
        .assets
        .get(&image.asset_id)
        .ok_or_else(|| OdtError::MissingAsset {
            asset_id: image.asset_id.clone(),
        })?;
    let href = asset_package_path(asset)?;
    let alt = image.alt_text.as_deref().unwrap_or_default();
    let caption = image
        .presentation
        .caption
        .as_deref()
        .filter(|caption| !caption.trim().is_empty());
    let caption_attr = caption
        .map(|caption| format!(" word900:caption=\"{}\"", escape_xml_attribute(caption)))
        .unwrap_or_default();
    let visible_caption_attr = caption
        .map(|_| " word900:visible-caption=\"true\"")
        .unwrap_or_default();
    let scale = image.presentation.scale_percent.clamp(25, 200);
    let style_name = if caption.is_some() {
        CAPTION_STYLES
            .iter()
            .find(|(alignment, _, _)| *alignment == image.presentation.alignment)
            .map_or(IMAGE_PARAGRAPH_STYLE, |(_, name, _)| *name)
    } else {
        IMAGE_ALIGNMENT_STYLES
            .iter()
            .find(|(alignment, _, _)| *alignment == image.presentation.alignment)
            .map_or(IMAGE_PARAGRAPH_STYLE, |(_, _, name)| *name)
    };
    let (width, height) = scaled_image_extents_emu(dimensions, scale);
    let width_inches = f64::from(width) / 914_400.0;
    let height_inches = f64::from(height) / 914_400.0;
    output.push_str(&format!(
        "<text:p text:style-name=\"{style_name}\"{visible_caption_attr}>\
         <draw:frame draw:name=\"{}\" text:anchor-type=\"as-char\" \
         svg:width=\"{width_inches:.6}in\" svg:height=\"{height_inches:.6}in\" \
         word900:alignment=\"{}\" word900:scale-percent=\"{}\"{}>\
         <draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>",
        escape_xml(&image.asset_id),
        image_alignment_name(image.presentation.alignment),
        scale,
        caption_attr,
        escape_xml(&href)
    ));
    if image.alt_text.is_some() {
        output.push_str("<svg:desc>");
        output.push_str(&escape_xml(alt).replace('\r', "&#13;"));
        output.push_str("</svg:desc>");
    }
    output.push_str("</draw:frame>");
    if let Some(caption) = caption {
        for line in caption.split('\n') {
            output.push_str("<text:line-break/>");
            output.push_str(&escape_xml(line).replace('\r', "&#13;"));
        }
    }
    output.push_str("</text:p>");
    Ok(())
}

fn render_bookmark(bookmark_id: Option<&str>, output: &mut String) {
    if let Some(id) = bookmark_id.and_then(sanitize_bookmark_id) {
        output.push_str("<text:bookmark text:name=\"");
        output.push_str(&escape_xml(&id));
        output.push_str("\"/>");
    }
}

fn image_alignment_name(alignment: ImageAlignment) -> &'static str {
    match alignment {
        ImageAlignment::Inline => "inline",
        ImageAlignment::Left => "left",
        ImageAlignment::Center => "center",
        ImageAlignment::Right => "right",
    }
}

fn is_image_paragraph_style(name: &str) -> bool {
    name == IMAGE_PARAGRAPH_STYLE
        || IMAGE_ALIGNMENT_STYLES
            .iter()
            .any(|(_, _, style)| *style == name)
        || CAPTION_STYLES.iter().any(|(_, style, _)| *style == name)
}

fn render_inlines(
    inlines: &[Inline],
    document: Option<&Document>,
    modified_date: Date,
    mut revisions: Option<&mut revisions::Writer>,
    output: &mut String,
) -> Result<(), OdtError> {
    let mut active_comments: Vec<String> = Vec::new();
    let legacy = revisions.as_ref().is_some_and(|writer| !writer.standard);
    let preserve_spaces = revisions.is_some()
        && !legacy
        && inlines.iter().any(|inline| inline.tracked_change.is_some());
    let mut remaining = inlines;
    while let Some(inline) = remaining.first() {
        let change = inline.tracked_change.as_ref();
        if change
            .is_some_and(|change| matches!(change.kind, TrackedChangeKind::ParagraphBreak { .. }))
        {
            return Err(OdtError::UnsupportedTrackedChange);
        }
        let mut group = &remaining[..1];
        let mut insertion = None;
        if let (Some(writer), Some(change)) = (
            revisions.as_deref_mut().filter(|writer| writer.standard),
            change,
        ) {
            let count = remaining
                .iter()
                .take_while(|node| node.tracked_change.as_ref() == Some(change))
                .count();
            group = &remaining[..count];
            if change.kind == TrackedChangeKind::Deletion {
                close_inactive_comments(&mut active_comments, &[], output);
                let id = writer.deleted_group(change, group, modified_date)?;
                output.push_str(&format!("<text:change text:change-id=\"{id}\"/>"));
                remaining = &remaining[count..];
                continue;
            }
            close_inactive_comments(&mut active_comments, &[], output);
            let id = writer.insertion(change, group)?;
            output.push_str(&format!("<text:change-start text:change-id=\"{id}\"/>"));
            insertion = Some(id);
        }
        for node in group {
            let next_comments = inline_comment_ids(node, document);
            close_inactive_comments(&mut active_comments, &next_comments, output);
            open_new_comments(&mut active_comments, &next_comments, document, output);
            let rendered = render_inline(node, document, modified_date, preserve_spaces);
            let legacy_change = node
                .tracked_change
                .as_ref()
                .filter(|change| legacy && validate_tracked_change_id(&change.id).is_ok());
            if let Some(change) = legacy_change {
                output.push_str(&format!(
                    "<text:span word900:change-id=\"{}\" word900:change-kind=\"{}\" word900:change-author=\"{}\" word900:change-created-at=\"{}\">{rendered}</text:span>",
                    escape_xml_attribute(&change.id),
                    tracked_change_kind_name(change.kind),
                    escape_xml_attribute(&change.author),
                    change.created_at.display_with_offset(Offset::UTC),
                ));
            } else {
                output.push_str(&rendered);
            }
        }
        if let Some(id) = insertion {
            output.push_str(&format!("<text:change-end text:change-id=\"{id}\"/>"));
        }
        remaining = &remaining[group.len()..];
    }
    close_inactive_comments(&mut active_comments, &[], output);
    Ok(())
}

fn render_inline(
    inline: &Inline,
    document: Option<&Document>,
    modified_date: Date,
    preserve_spaces: bool,
) -> String {
    if let Some(reference) = inline.note_reference.as_ref() {
        return render_note(reference, document);
    }
    let mut rendered = if let Some(field) = inline.field {
        let rendered = render_page_field(field, &inline.text, modified_date);
        if field.date_pattern().is_none() {
            return rendered;
        }
        rendered
    } else if preserve_spaces {
        render_note_body(&inline.text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        escape_xml(&inline.text)
            .replace("\r\n", "\n")
            .replace(['\n', '\r'], "<text:line-break/>")
    };
    if let Some(style_name) = text_style_name(&inline.marks, &inline.style) {
        rendered = format!(
            "<text:span text:style-name=\"{}\">{rendered}</text:span>",
            escape_xml(&style_name)
        );
    }
    if let Some(href) = inline.link.as_deref().and_then(sanitize_text_href) {
        rendered = format!(
            "<text:a xlink:href=\"{}\">{rendered}</text:a>",
            escape_xml(&href)
        );
    }
    rendered
}

fn render_note(reference: &InlineNoteReference, document: Option<&Document>) -> String {
    let Ok(reference) = validate_note_reference(reference) else {
        return escape_xml(&reference.label);
    };
    let Some(note) = document.and_then(|document| document.notes.get(&reference.id)) else {
        return escape_xml(&reference.label);
    };
    if note.kind != reference.kind {
        return escape_xml(&reference.label);
    }
    let citation = escape_xml(&reference.label);
    let custom_label = if reference.label.bytes().all(|byte| byte.is_ascii_digit()) {
        String::new()
    } else {
        format!(" text:label=\"{citation}\"")
    };
    format!(
        "<text:note text:id=\"{}\" text:note-class=\"{}\" word900:note-id=\"{}\" word900:note-kind=\"{}\">\
         <text:note-citation{custom_label}>{citation}</text:note-citation>\
         <text:note-body><text:p>{}</text:p></text:note-body>\
         </text:note>",
        escape_xml(&reference.id),
        note_kind_name(reference.kind),
        escape_xml(&reference.id),
        note_kind_name(reference.kind),
        render_note_body(&note.body),
    )
}

fn render_note_body(body: &str) -> String {
    let escaped = escape_xml(body);
    let mut output = String::new();
    let mut chars = escaped.char_indices().peekable();
    let mut plain_start = 0;
    while let Some((index, ch)) = chars.next() {
        let markup = match ch {
            '\n' => "<text:line-break/>".to_string(),
            '\t' => "<text:tab/>".to_string(),
            ' ' => {
                let mut spaces = 1;
                while chars.next_if(|(_, next)| *next == ' ').is_some() {
                    spaces += 1;
                }
                let end = index + spaces;
                if spaces == 1
                    && index != 0
                    && end != escaped.len()
                    && !escaped[..index].ends_with(['\n', '\t'])
                    && !escaped[end..].starts_with(['\n', '\t'])
                {
                    continue;
                }
                let mut encoded = String::new();
                while spaces > 1000 {
                    encoded.push_str("<text:s text:c=\"1000\"/>");
                    spaces -= 1000;
                }
                encoded.push_str(&format!("<text:s text:c=\"{spaces}\"/>"));
                encoded
            }
            _ => continue,
        };
        output.push_str(&escaped[plain_start..index]);
        output.push_str(&markup);
        plain_start = chars.peek().map_or(escaped.len(), |(next, _)| *next);
    }
    output.push_str(&escaped[plain_start..]);
    output
}

fn note_kind_name(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Footnote => "footnote",
        NoteKind::Endnote => "endnote",
    }
}

fn parse_note_kind(value: &str) -> Option<NoteKind> {
    match value {
        "footnote" => Some(NoteKind::Footnote),
        "endnote" => Some(NoteKind::Endnote),
        _ => None,
    }
}

fn tracked_change_kind_name(kind: TrackedChangeKind) -> &'static str {
    match kind {
        TrackedChangeKind::Insertion => "insertion",
        TrackedChangeKind::Deletion => "deletion",
        TrackedChangeKind::ParagraphBreak { .. } => "paragraph-break",
    }
}

fn parse_tracked_change_kind(value: &str) -> Option<TrackedChangeKind> {
    match value {
        "insertion" => Some(TrackedChangeKind::Insertion),
        "deletion" => Some(TrackedChangeKind::Deletion),
        _ => None,
    }
}

fn inline_comment_ids(inline: &Inline, document: Option<&Document>) -> Vec<String> {
    let Some(document) = document else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for id in &inline.comment_ids {
        if ids.contains(id) {
            continue;
        }
        if validate_comment_id(id).is_ok() && document.comments.contains_key(id) {
            ids.push(id.clone());
        }
    }
    ids
}

fn close_inactive_comments(active: &mut Vec<String>, next: &[String], output: &mut String) {
    let common_prefix = active
        .iter()
        .zip(next.iter())
        .take_while(|(left, right)| left == right)
        .count();
    while active.len() > common_prefix {
        let id = active.pop().expect("checked active comment");
        output.push_str(&format!(
            "<office:annotation-end office:name=\"{}\"/>",
            escape_xml(&id)
        ));
    }
}

fn open_new_comments(
    active: &mut Vec<String>,
    next: &[String],
    document: Option<&Document>,
    output: &mut String,
) {
    let Some(document) = document else {
        return;
    };
    for id in next {
        if active.contains(id) {
            continue;
        }
        if let Some(comment) = document.comments.get(id) {
            output.push_str(&render_annotation_start(comment));
            active.push(id.clone());
        }
    }
}

fn render_annotation_start(comment: &CommentThread) -> String {
    let resolved = if comment.resolved { "true" } else { "false" };
    let body = comment
        .body
        .split('\n')
        .map(|line| format!("<text:p>{}</text:p>", escape_xml(line)))
        .collect::<String>();
    format!(
        "<office:annotation office:name=\"{}\" word900:comment-id=\"{}\" word900:resolved=\"{}\">\
         <dc:creator>{}</dc:creator><dc:date>{}</dc:date>{body}\
         </office:annotation>",
        escape_xml(&comment.id),
        escape_xml(&comment.id),
        resolved,
        escape_xml(&comment.author),
        escape_xml(
            &comment
                .created_at
                .display_with_offset(Offset::UTC)
                .to_string()
        ),
    )
}

fn render_date_styles(output: &mut String) {
    for style in &DATE_STYLES {
        render_date_style(style, output);
    }
}

fn render_date_style(style: &DateStyle, output: &mut String) {
    output.push_str(&format!(
        "<number:date-style style:name=\"{}\" number:format-source=\"fixed\" number:automatic-order=\"false\">",
        style.name,
    ));
    for (index, component) in style.components.into_iter().enumerate() {
        if index > 0 {
            output.push_str(&format!("<number:text>{}</number:text>", style.separator));
        }
        output.push_str(&format!(
            "<number:{component} number:style=\"{}\"/>",
            style.width
        ));
    }
    output.push_str("</number:date-style>");
}

fn scan_date_styles(xml: &str, part: &str) -> Result<DateStyleMatches, OdtError> {
    let mut matches = DateStyleMatches::default();
    if xml.is_empty() {
        return Ok(matches);
    }

    // The package preflight already checked XML size, depth and entity declarations.
    // Inspect only direct definitions in the part's style containers.
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0_usize;
    loop {
        let offset = reader.buffer_position() as usize;
        let (start, empty) = match reader.read_event().map_err(|err| xml_error(part, err))? {
            Event::Start(start) => (start, false),
            Event::Empty(start) => (start, true),
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Event::Eof => return Ok(matches),
            _ => continue,
        };
        let (ns, local) = reader.resolver().resolve_element(start.name());
        if depth == 1
            && ns == ResolveResult::Bound(OFFICE_NAMESPACE)
            && matches!(local.as_ref(), b"body" | b"master-styles")
        {
            return Ok(matches);
        }
        if depth == 0
            || (depth == 1
                && ns == ResolveResult::Bound(OFFICE_NAMESPACE)
                && matches!(local.as_ref(), b"styles" | b"automatic-styles"))
        {
            if !empty {
                depth += 1;
            }
            continue;
        }

        let is_date = local.as_ref() == b"date-style";
        let name = if depth == 2 && ns == ResolveResult::Bound(NUMBER_NAMESPACE) {
            numeric_style_name(&start, reader.resolver(), part)?
        } else {
            None
        };
        let start_end = reader.buffer_position();
        if let Some(NumericStyleName::Writer(id)) = name {
            if !matches.writer_overflow && !matches.writer.contains_key(&id) && is_date && !empty {
                if let Some(candidates) =
                    writer_date_style_candidates(&start, reader.resolver(), part)?
                {
                    let field = read_writer_date_style(&mut reader, &start, candidates, part)?;
                    if field.is_some() && matches.writer.len() < MAX_WRITER_DATE_STYLE_NAMES {
                        matches.writer_definition_ends.insert(start_end);
                    }
                    matches.insert_writer(id, field);
                    continue;
                }
            }
            matches.insert_writer(id, None);
        }
        let canonical_date = is_date
            && reader.resolver().resolve_attribute(QName(b"style:name")).0
                == ResolveResult::Bound(STYLE_NAMESPACE);
        if !empty {
            reader
                .read_to_end(start.name())
                .map_err(|err| xml_error(part, err))?;
        }
        if let Some(NumericStyleName::Native(slot)) = name {
            // Trust the exact native definition and reject duplicate uses of its name.
            if canonical_date && matches.native[slot] == DateStyleMatch::Missing {
                let mut expected = String::new();
                render_date_style(&DATE_STYLES[slot], &mut expected);
                let definition = &xml.as_bytes()[offset..reader.buffer_position() as usize];
                if definition == expected.as_bytes() {
                    matches.native[slot] = DateStyleMatch::Native;
                    continue;
                }
            }
            matches.native[slot] = DateStyleMatch::Conflict;
        }
    }
}

fn numeric_style_name(
    start: &BytesStart<'_>,
    resolver: &quick_xml::name::NamespaceResolver,
    part: &str,
) -> Result<Option<NumericStyleName>, OdtError> {
    for attribute in start.attributes().with_checks(true) {
        let attribute = attribute.map_err(|err| xml_error(part, err))?;
        let (ns, local) = resolver.resolve_attribute(attribute.key);
        if ns == ResolveResult::Bound(STYLE_NAMESPACE) && local.as_ref() == b"name" {
            let name = attribute
                .decoded_and_normalized_value(XmlVersion::Implicit1_0, start.decoder())
                .map_err(|err| xml_error(part, err))?;
            if let Some(slot) = DATE_STYLES.iter().position(|style| style.name == name) {
                return Ok(Some(NumericStyleName::Native(slot)));
            }
            return Ok(writer_date_style_id(&name).map(NumericStyleName::Writer));
        }
    }
    Ok(None)
}

fn writer_date_style_id(name: &str) -> Option<u32> {
    let digits = name.strip_prefix('N')?;
    if digits.len() > 10
        || (digits.len() > 1 && digits.starts_with('0'))
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    digits.parse().ok()
}

fn writer_date_style_candidates(
    start: &BytesStart<'_>,
    resolver: &quick_xml::name::NamespaceResolver,
    part: &str,
) -> Result<Option<[bool; DATE_STYLES.len()]>, OdtError> {
    let mut automatic_order = None;
    let mut language_source = None;
    let mut name_seen = false;
    for attribute in start.attributes().with_checks(true) {
        let attribute = attribute.map_err(|err| xml_error(part, err))?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let (ns, local) = resolver.resolve_attribute(attribute.key);
        if ns == ResolveResult::Bound(STYLE_NAMESPACE) && local.as_ref() == b"name" {
            if name_seen {
                return Ok(None);
            }
            name_seen = true;
            continue;
        }
        if ns != ResolveResult::Bound(NUMBER_NAMESPACE) {
            return Ok(None);
        }
        match (local.as_ref(), attribute.value.as_ref()) {
            (b"automatic-order", b"true" | b"false") if automatic_order.is_none() => {
                automatic_order = Some(attribute.value.as_ref() == b"true");
            }
            (b"format-source", b"language" | b"fixed") if language_source.is_none() => {
                language_source = Some(attribute.value.as_ref() == b"language");
            }
            _ => return Ok(None),
        }
    }
    // Writer marks its two locale-derived MDY styles as automatic. The actual
    // component order and widths still have to match those two formats.
    Ok(match (automatic_order, language_source) {
        (Some(true), Some(true)) => Some([true, false, false, false]),
        (Some(true), None) => Some([false, true, false, false]),
        (None | Some(false), None | Some(false)) => Some([true; DATE_STYLES.len()]),
        _ => None,
    })
}

fn read_writer_date_style(
    reader: &mut NsReader<&[u8]>,
    root: &BytesStart<'_>,
    mut candidates: [bool; DATE_STYLES.len()],
    part: &str,
) -> Result<Option<PageField>, OdtError> {
    let mut index = 0;
    loop {
        let (child, empty) = match reader.read_event().map_err(|err| xml_error(part, err))? {
            Event::Start(child) => (child, false),
            Event::Empty(child) => (child, true),
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => continue,
            Event::End(_) => {
                return Ok((index == 5)
                    .then(|| candidates.iter().position(|&candidate| candidate))
                    .flatten()
                    .map(|slot| DATE_STYLES[slot].field));
            }
            Event::Eof => return Ok(None),
            _ => break,
        };
        let (namespace, local) = reader.resolver().resolve_element(child.name());
        let width = if namespace == ResolveResult::Bound(NUMBER_NAMESPACE) {
            writer_date_component_width(&child, reader.resolver(), part)?
        } else {
            None
        };
        let value = if empty {
            None
        } else {
            Some(
                reader
                    .read_text(child.name())
                    .map_err(|err| xml_error(part, err))?,
            )
        };
        if index >= 5 || width.is_none() {
            break;
        }
        for (candidate, style) in candidates.iter_mut().zip(&DATE_STYLES) {
            *candidate &= if index % 2 == 0 {
                local.as_ref() == style.components[index / 2].as_bytes()
                    && width == Some(style.width)
                    && value.as_ref().is_none_or(|value| value.is_empty())
            } else {
                local.as_ref() == b"text"
                    && width == Some("")
                    && value
                        .as_ref()
                        .is_some_and(|value| value[..] == [style.separator as u8])
            };
        }
        if !candidates.iter().any(|&candidate| candidate) {
            break;
        }
        index += 1;
    }
    reader
        .read_to_end(root.name())
        .map_err(|err| xml_error(part, err))?;
    Ok(None)
}

fn writer_date_component_width(
    start: &BytesStart<'_>,
    resolver: &quick_xml::name::NamespaceResolver,
    part: &str,
) -> Result<Option<&'static str>, OdtError> {
    let separator = local_name(start.name().as_ref()) == b"text";
    let mut width = None;
    for attribute in start.attributes().with_checks(true) {
        let attribute = attribute.map_err(|err| xml_error(part, err))?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let (ns, local) = resolver.resolve_attribute(attribute.key);
        if separator
            || width.is_some()
            || ns != ResolveResult::Bound(NUMBER_NAMESPACE)
            || local.as_ref() != b"style"
        {
            return Ok(None);
        }
        width = match attribute.value.as_ref() {
            b"long" => Some("long"),
            b"short" => Some("short"),
            _ => return Ok(None),
        };
    }
    Ok(Some(width.unwrap_or(if separator { "" } else { "short" })))
}

fn parse_date_field(
    start: &BytesStart<'_>,
    styles: &DateStyleMatches,
    warnings: &mut Vec<DocumentWarning>,
) -> Result<Option<PageField>, OdtError> {
    if matches!(attr_value(start, b"fixed")?.as_deref(), Some("true" | "1"))
        || attr_value(start, b"date-adjust")?.is_some()
    {
        // Keep the displayed value for fixed or offset dates.
        return Ok(None);
    }

    let Some(style_name) = attr_value(start, b"data-style-name")? else {
        return Ok(Some(PageField::Date));
    };
    if let Some(field) = styles.field(&style_name) {
        return Ok(Some(field));
    }

    let code = "odt_unsupported_date_style";
    if !warnings.iter().any(|warning| warning.code == code) {
        warnings.push(DocumentWarning {
            code: code.to_string(),
            message: "A date field with an unsupported format was imported as visible text"
                .to_string(),
        });
    }
    Ok(None)
}

fn is_native_date_style(start: &BytesStart<'_>) -> Result<bool, OdtError> {
    if start.name().as_ref() != b"number:date-style" {
        return Ok(false);
    }
    let name = attr_value_exact(start, b"style:name")?;
    Ok(DATE_STYLES
        .iter()
        .any(|style| Some(style.name) == name.as_deref()))
}

fn render_page_field(field: PageField, fallback: &str, modified_date: Date) -> String {
    let text = if fallback.is_empty() {
        field.fallback_text()
    } else {
        fallback
    };
    match field {
        PageField::PageNumber => {
            format!("<text:page-number>{}</text:page-number>", escape_xml(text))
        }
        PageField::PageCount => format!("<text:page-count>{}</text:page-count>", escape_xml(text)),
        PageField::Date => format!("<text:date>{}</text:date>", escape_xml(text)),
        PageField::DateMdyShort | PageField::DateMdy | PageField::DateDmy | PageField::DateIso => {
            let style = DATE_STYLES
                .iter()
                .find(|style| style.field == field)
                .expect("each formatted date field has an ODF style");
            format!(
                "<text:date style:data-style-name=\"{}\" text:fixed=\"false\">{}</text:date>",
                style.name,
                escape_xml(&field.display_text(modified_date)),
            )
        }
    }
}

fn render_meta_xml(document: &Document) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" office:version=\"1.3\">\
         <office:meta><dc:title>{}</dc:title><meta:generator>900Word</meta:generator></office:meta>\
         </office:document-meta>",
        escape_xml(&document.meta.title)
    )
}

fn render_styles_xml(document: &Document) -> String {
    let default_page = PageSetup::default();
    let page = document
        .sections
        .first()
        .map(|section| &section.page)
        .unwrap_or(&default_page);
    let mut output = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <office:document-styles \
         xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
         xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
         xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" \
         xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         xmlns:word900=\"urn:900labs:900word:metadata\" \
         office:version=\"1.3\">\
         <office:styles>{}{}{}{}</office:styles>\
         <office:automatic-styles>{}",
        render_page_break_style(),
        if starts_with_page_break(document) {
            format!("<style:style style:name=\"{BLANK_START_STYLE}\" style:family=\"paragraph\"/>")
        } else {
            String::new()
        },
        render_image_paragraph_styles(),
        if toc::live_export(document).is_some() {
            toc::render_styles()
        } else {
            String::new()
        },
        render_page_layout_style(page)
    );
    render_date_styles(&mut output);
    if let Some(section) = document.sections.first() {
        let regions = &section.page_regions;
        let mut styles = BTreeSet::new();
        for region in [
            &regions.header,
            &regions.footer,
            &regions.first_header,
            &regions.first_footer,
            &regions.even_header,
            &regions.even_footer,
        ] {
            for block in &region.blocks {
                let PageRegionBlock::Paragraph(paragraph) = block;
                collect_text_styles_from_inlines(&paragraph.inlines, &mut styles);
            }
        }
        for name in styles {
            output.push_str(&render_text_style(&name));
        }
    }
    output.push_str("</office:automatic-styles>");

    let default_regions = PageRegions::default();
    let regions = document
        .sections
        .first()
        .map_or(&default_regions, |section| &section.page_regions);
    output.push_str(&format!(
        "<office:master-styles><style:master-page style:name=\"{MASTER_PAGE_STYLE}\" style:page-layout-name=\"{PAGE_LAYOUT_STYLE}\" word900:different-first-page=\"{}\" word900:different-even-pages=\"{}\">",
        regions.different_first_page, regions.different_even_pages
    ));
    let modified_date = document.meta.modified_date();
    for (name, regular, first, even) in [
        (
            "header",
            &regions.header,
            &regions.first_header,
            &regions.even_header,
        ),
        (
            "footer",
            &regions.footer,
            &regions.first_footer,
            &regions.even_footer,
        ),
    ] {
        let needs_regular = (regions.different_first_page && first.has_content())
            || (regions.different_even_pages && even.has_content());
        render_page_region(
            &format!("style:{name}"),
            regular,
            needs_regular,
            modified_date,
            &mut output,
        );
        for (suffix, region, enabled) in [
            ("left", even, regions.different_even_pages),
            ("first", first, regions.different_first_page),
        ] {
            // An enabled empty slot suppresses regular content. A disabled slot keeps
            // its editable content in the private namespace, outside ODF page layout.
            let prefix = if enabled { "style" } else { "word900" };
            render_page_region(
                &format!("{prefix}:{name}-{suffix}"),
                region,
                enabled && (regular.has_content() || needs_regular),
                modified_date,
                &mut output,
            );
        }
    }
    output.push_str("</style:master-page></office:master-styles></office:document-styles>");
    output
}

fn render_image_paragraph_styles() -> String {
    let mut xml =
        format!("<style:style style:name=\"{IMAGE_PARAGRAPH_STYLE}\" style:family=\"paragraph\"/>");
    for (_, alignment, name) in IMAGE_ALIGNMENT_STYLES {
        let format = ParagraphFormat {
            alignment: Some(alignment),
            ..ParagraphFormat::default()
        };
        xml.push_str(&render_paragraph_style(name, None, Some(&format)));
    }
    for (_, name, alignment) in CAPTION_STYLES {
        xml.push_str(&format!(
            "<style:style style:name=\"{name}\" style:family=\"paragraph\">"
        ));
        if let Some(alignment) = alignment {
            xml.push_str(&format!(
                "<style:paragraph-properties fo:text-align=\"{alignment}\"/>"
            ));
        }
        xml.push_str("</style:style>");
    }
    xml
}

fn render_page_region(
    tag: &str,
    region: &PageRegion,
    emit_empty: bool,
    modified_date: Date,
    output: &mut String,
) {
    if region.blocks.is_empty() {
        if emit_empty {
            // Writer shares or drops a self-closing region. An empty paragraph
            // establishes an active region even when its visible content is blank.
            output.push_str(&format!(
                "<{tag} word900:blank-region=\"true\"><text:p/></{tag}>"
            ));
        }
        return;
    }
    output.push('<');
    output.push_str(tag);
    output.push('>');
    for block in &region.blocks {
        let PageRegionBlock::Paragraph(paragraph) = block;
        output.push_str("<text:p>");
        render_inlines(&paragraph.inlines, None, modified_date, None, output)
            .expect("page regions do not write tracked changes");
        output.push_str("</text:p>");
    }
    output.push_str("</");
    output.push_str(tag);
    output.push('>');
}

fn render_manifest_xml(pictures: &[(String, &AssetRef)]) -> String {
    let mut output = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\
         <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{ODT_MIME_TYPE}\"/>\
         <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
         <manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"text/xml\"/>\
         <manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>"
    );

    for (path, asset) in pictures {
        output.push_str(&format!(
            "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>",
            escape_xml(path),
            escape_xml(&asset.media_type)
        ));
    }

    output.push_str("</manifest:manifest>");
    output
}

fn image_assets_in_document(document: &Document) -> Result<Vec<&AssetRef>, OdtError> {
    let mut ids = BTreeSet::new();
    for section in &document.sections {
        collect_image_asset_ids_from_blocks(&section.blocks, &mut ids);
    }

    ids.into_iter()
        .map(|asset_id| {
            document
                .assets
                .get(&asset_id)
                .ok_or(OdtError::MissingAsset { asset_id })
        })
        .collect()
}

fn collect_image_asset_ids_from_blocks(blocks: &[Block], ids: &mut BTreeSet<String>) {
    for block in blocks {
        match block {
            Block::Image(image) => {
                ids.insert(image.asset_id.clone());
            }
            Block::List(list) => {
                for item in &list.items {
                    collect_image_asset_ids_from_blocks(&item.blocks, ids);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_image_asset_ids_from_blocks(&cell.blocks, ids);
                    }
                }
            }
            _ => {}
        }
    }
}

fn asset_package_path(asset: &AssetRef) -> Result<String, OdtError> {
    if !safe_asset_name(&asset.id) {
        return Err(OdtError::UnsafeAssetName {
            asset_id: asset.id.clone(),
        });
    }
    Ok(format!("Pictures/{}", asset.id))
}

fn validate_image_asset(asset: &AssetRef) -> Result<Option<(u32, u32)>, OdtError> {
    let (detected, dimensions) = validated_image_type_and_size(&asset.bytes).ok_or_else(|| {
        OdtError::UnsupportedImageType {
            name: asset.id.clone(),
        }
    })?;
    if asset.media_type != detected || asset.byte_len != asset.bytes.len() {
        return Err(OdtError::UnsupportedImageType {
            name: asset.id.clone(),
        });
    }
    Ok(dimensions)
}

fn safe_asset_name(value: &str) -> bool {
    !value.is_empty()
        && !value.contains('/')
        && !value.contains('\\')
        && !value.contains("..")
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '@'))
}

fn safe_style_name(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
}

fn collect_text_style_names(document: &Document) -> BTreeSet<String> {
    let mut styles = BTreeSet::new();
    for section in &document.sections {
        collect_text_styles_from_blocks(&section.blocks, &mut styles);
    }
    styles
}

fn collect_paragraph_direct_styles(document: &Document) -> BTreeMap<String, ParagraphFormat> {
    let mut styles = BTreeMap::new();
    for section in &document.sections {
        collect_paragraph_styles_from_blocks(&section.blocks, &mut styles);
    }
    styles
}

fn collect_paragraph_styles_from_blocks(
    blocks: &[Block],
    styles: &mut BTreeMap<String, ParagraphFormat>,
) {
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                if !paragraph.format.is_default() {
                    styles.insert(
                        paragraph_style_name(paragraph.style.as_str(), &paragraph.format),
                        paragraph.format.clone(),
                    );
                }
            }
            Block::List(list) => {
                for item in &list.items {
                    collect_paragraph_styles_from_blocks(&item.blocks, styles);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_paragraph_styles_from_blocks(&cell.blocks, styles);
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_text_styles_from_blocks(blocks: &[Block], styles: &mut BTreeSet<String>) {
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                collect_text_styles_from_inlines(&paragraph.inlines, styles)
            }
            Block::Heading(heading) => collect_text_styles_from_inlines(&heading.inlines, styles),
            Block::List(list) => {
                for item in &list.items {
                    collect_text_styles_from_blocks(&item.blocks, styles);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_text_styles_from_blocks(&cell.blocks, styles);
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_text_styles_from_inlines(inlines: &[Inline], styles: &mut BTreeSet<String>) {
    for inline in inlines {
        if let Some(style_name) = text_style_name(&inline.marks, &inline.style) {
            styles.insert(style_name);
        }
    }
}

#[derive(Debug, Default)]
struct PageBreakStyle {
    parent: Option<String>,
    before: Option<bool>,
    after: Option<bool>,
}

#[derive(Debug, Default, Clone, Copy)]
struct TextPageBreaks {
    before: bool,
    after: bool,
    carrier: bool,
}

fn collect_page_break_styles(
    xml: &str,
    part_name: &str,
    styles: &mut BTreeMap<String, PageBreakStyle>,
) -> Result<(), OdtError> {
    let mut reader = Reader::from_str(xml);
    let mut depth = 0_usize;
    let mut in_style_collection = false;
    let mut active_name = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|err| xml_error(part_name, err))?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(start) | Event::Empty(start) => {
                match (depth, start.name().as_ref()) {
                    (1, b"office:body" | b"office:master-styles") => break,
                    (1, b"office:styles" | b"office:automatic-styles") => {
                        in_style_collection = !empty;
                    }
                    (2, b"style:style") if in_style_collection => {
                        if attr_value_exact(&start, b"style:family")?.as_deref()
                            == Some("paragraph")
                        {
                            if let Some(name) = attr_value_exact(&start, b"style:name")?
                                .filter(|value| safe_style_name(value))
                            {
                                let parent = attr_value_exact(&start, b"style:parent-style-name")?
                                    .filter(|value| safe_style_name(value));
                                styles.insert(
                                    name.clone(),
                                    PageBreakStyle {
                                        parent,
                                        ..Default::default()
                                    },
                                );
                                active_name = (!empty).then_some(name);
                            }
                        }
                    }
                    (3, b"style:paragraph-properties") => {
                        if let Some(style) =
                            active_name.as_ref().and_then(|name| styles.get_mut(name))
                        {
                            style.before = attr_value_exact(&start, b"fo:break-before")?
                                .map(|value| value == "page");
                            style.after = attr_value_exact(&start, b"fo:break-after")?
                                .map(|value| value == "page");
                        }
                    }
                    _ => {}
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 2 {
                    active_name = None;
                }
                if depth == 1 {
                    in_style_collection = false;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

struct ContentStyleIndexes {
    image_styles: ImageStyles,
    table_column_styles: table_widths::ColumnStyles,
    text_styles: text_styles::TextStyles,
}

fn parse_content_xml(
    content: &str,
    asset_payloads: &BTreeMap<String, AssetPayload>,
    page_break_styles: BTreeMap<String, PageBreakStyle>,
    legacy_soft_page_breaks: bool,
    shared_date_styles: &DateStyleMatches,
    style_indexes: ContentStyleIndexes,
) -> Result<Document, OdtError> {
    let mut reader = NsReader::from_str(content);
    reader.config_mut().trim_text(false);

    let annotations = scan_annotation_ids(content)?;
    let mut date_styles = scan_date_styles(content, "content.xml")?;
    // Writer may reference date styles in styles.xml from the body, even if
    // those definitions live in that part's automatic style container.
    date_styles.inherit_writer(shared_date_styles);
    let revisions = revisions::Revisions::read(content, &style_indexes.text_styles)?;
    let mut state = ParseState::new(
        asset_payloads,
        annotations,
        date_styles,
        page_break_styles,
        legacy_soft_page_breaks,
        style_indexes,
    );
    state.track_changes.recording = revisions.recording.unwrap_or_default();
    if revisions.unsupported {
        state.warn_unsupported_revision();
    }
    state.revisions = revisions;
    let mut xml_depth = 0_usize;
    let mut body_scope = 0_usize;
    loop {
        match reader
            .read_event()
            .map_err(|err| xml_error("content.xml", err))?
        {
            Event::Start(start)
                if body_scope == 3
                    && state.can_read_native_toc()
                    && toc::is_index(&start, reader.resolver()) =>
            {
                let candidate = toc::read(&mut reader, &start, &mut state)?;
                state.record_native_toc(candidate);
            }
            Event::Start(start) => {
                let resolver = reader.resolver();
                state.direct_body_child = xml_depth == 3 && body_scope == 3;
                if xml_depth == body_scope && body_scope < 3 {
                    let (namespace, name) = resolver.resolve_element(start.name());
                    let expected: [&[u8]; 3] = [b"document-content", b"body", b"text"];
                    if namespace == ResolveResult::Bound(OFFICE_NAMESPACE)
                        && name.as_ref() == expected[body_scope]
                    {
                        body_scope += 1;
                    }
                }
                xml_depth += 1;
                state.start(&start, reader.buffer_position(), resolver)?
            }
            Event::Empty(start) => {
                state.direct_body_child = xml_depth == 3 && body_scope == 3;
                state.empty(&start, reader.buffer_position(), reader.resolver())?
            }
            Event::End(end) => {
                xml_depth = xml_depth.saturating_sub(1);
                body_scope = body_scope.min(xml_depth);
                state.end(end.name().as_ref())?;
            }
            Event::Text(text) => {
                state.text(
                    &text
                        .xml10_content()
                        .map_err(|err| xml_error("content.xml", err))?,
                );
            }
            Event::CData(text) => {
                state.text(
                    &text
                        .xml10_content()
                        .map_err(|err| xml_error("content.xml", err))?,
                );
            }
            Event::GeneralRef(reference) => {
                if let Some(text) = decode_general_ref(
                    &reference
                        .xml10_content()
                        .map_err(|err| xml_error("content.xml", err))?,
                ) {
                    state.text(&text);
                }
            }
            Event::DocType(_) => {
                return Err(OdtError::XmlEntityDeclaration {
                    name: "content.xml".to_string(),
                })
            }
            Event::Eof => break,
            _ => {}
        }
    }

    state.into_document(content)
}

#[derive(Debug, Default)]
struct AnnotationIds {
    reserved: BTreeSet<String>,
    range_markers: BTreeSet<u64>,
    reserved_note_ids: BTreeSet<String>,
}

fn scan_annotation_ids(content: &str) -> Result<AnnotationIds, OdtError> {
    let mut ids = AnnotationIds::default();
    let mut pending = BTreeMap::<String, Vec<(u64, bool)>>::new();
    let mut reader = Reader::from_str(content);
    let mut hidden_depth = 0_usize;
    loop {
        let start = match reader
            .read_event()
            .map_err(|err| xml_error("content.xml", err))?
        {
            Event::Start(start) if local_name(start.name().as_ref()) == b"tracked-changes" => {
                reader
                    .read_to_end(start.name())
                    .map_err(|err| xml_error("content.xml", err))?;
                continue;
            }
            Event::Start(start) => {
                if hidden_depth > 0 {
                    hidden_depth += 1;
                } else if local_name(start.name().as_ref()) == b"section"
                    && !section_is_visible(&start)?
                {
                    hidden_depth = 1;
                }
                start
            }
            Event::Empty(start) => start,
            Event::End(_) => {
                hidden_depth = hidden_depth.saturating_sub(1);
                continue;
            }
            Event::Eof => return Ok(ids),
            _ => continue,
        };
        let visible = hidden_depth == 0;
        let position = reader.buffer_position();
        match local_name(start.name().as_ref()) {
            b"note" if visible && ids.reserved_note_ids.len() < word_core::MAX_NOTES => {
                if let Some(id) = attr_value_exact(&start, b"word900:note-id")?
                    .and_then(|value| validate_note_id(&value).ok())
                    .filter(|id| id.starts_with("note-writer-"))
                {
                    ids.reserved_note_ids.insert(id);
                }
            }
            b"annotation" => {
                let name = attr_value(&start, b"name")?;
                if let Some(name) = &name {
                    pending
                        .entry(name.clone())
                        .or_default()
                        .push((position, visible));
                }
                if visible {
                    for value in [attr_value_exact(&start, b"word900:comment-id")?, name]
                        .into_iter()
                        .flatten()
                    {
                        if let Ok(id) = validate_comment_id(&value) {
                            ids.reserved.insert(id);
                        }
                    }
                }
            }
            b"annotation-end" => {
                if let Some(name) = attr_value(&start, b"name")? {
                    if let Some((opening_position, true)) =
                        pending.get_mut(&name).and_then(Vec::pop)
                    {
                        if visible {
                            ids.range_markers.extend([opening_position, position]);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn section_is_visible(start: &BytesStart<'_>) -> Result<bool, OdtError> {
    // Conditions can reference state the importer cannot evaluate. Unknown visibility
    // values also suppress the section so a recipient only sees known-visible content.
    for attr in start.attributes().with_checks(true) {
        let attr = attr.map_err(|err| xml_error("content.xml", err))?;
        let name = local_name(attr.key.as_ref());
        if name == b"condition" {
            return Ok(false);
        }
        let visible_value = match name {
            b"display" => "true",
            b"visibility" => "visible",
            b"is-hidden" => "false",
            _ => continue,
        };
        let value = attr
            .decoded_and_normalized_value(XmlVersion::Implicit1_0, start.decoder())
            .map_err(|err| xml_error("content.xml", err))?;
        if value.trim() != visible_value {
            return Ok(false);
        }
    }
    Ok(true)
}

fn prune_unanchored_imported_comments(document: &mut Document) {
    if document.comments.is_empty() {
        return;
    }
    let mut anchored = BTreeSet::new();
    for section in &document.sections {
        collect_imported_comment_anchor_ids_from_blocks(&section.blocks, &mut anchored);
    }
    let before = document.comments.len();
    document.comments.retain(|id, _| anchored.contains(id));
    if document.comments.len() != before {
        document.warnings.push(DocumentWarning {
            code: "odt_unanchored_comment".to_string(),
            message: "Comments without a supported text range were omitted during import"
                .to_string(),
        });
    }
}

fn collect_imported_comment_anchor_ids_from_blocks(blocks: &[Block], ids: &mut BTreeSet<String>) {
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                collect_imported_comment_anchor_ids_from_inlines(&paragraph.inlines, ids);
            }
            Block::Heading(heading) => {
                collect_imported_comment_anchor_ids_from_inlines(&heading.inlines, ids);
            }
            Block::List(list) => {
                for item in &list.items {
                    collect_imported_comment_anchor_ids_from_blocks(&item.blocks, ids);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_imported_comment_anchor_ids_from_blocks(&cell.blocks, ids);
                    }
                }
            }
            Block::TableOfContents(_) | Block::Image(_) | Block::PageBreak => {}
        }
    }
}

fn collect_imported_comment_anchor_ids_from_inlines(
    inlines: &[Inline],
    ids: &mut BTreeSet<String>,
) {
    for inline in inlines {
        for id in &inline.comment_ids {
            if validate_comment_id(id).is_ok() {
                ids.insert(id.clone());
            }
        }
    }
}

#[derive(Debug, Default)]
struct ParsedPageRegions {
    layout_name: Option<String>,
    regions: PageRegions,
    warnings: Vec<DocumentWarning>,
}

fn parse_page_regions_xml(
    styles: &str,
    date_styles: DateStyleMatches,
) -> Result<ParsedPageRegions, OdtError> {
    let mut reader = NsReader::from_str(styles);
    reader.config_mut().trim_text(false);

    let mut state = PageRegionParseState {
        date_styles,
        ..PageRegionParseState::default()
    };
    let mut depth = 0_usize;
    loop {
        match reader
            .read_event()
            .map_err(|err| xml_error("styles.xml", err))?
        {
            Event::Start(start) => {
                state.begin_element(&start, reader.resolver(), depth, false)?;
                depth += 1;
            }
            Event::Empty(start) => state.begin_element(&start, reader.resolver(), depth, true)?,
            Event::End(end) => {
                depth = depth.saturating_sub(1);
                state.end_element(end.name().as_ref(), depth);
            }
            Event::Text(text) => {
                if state.unsupported_depth == 0 {
                    if let Some(active) = state.active_text.as_mut() {
                        active.text.push_str(
                            &text
                                .xml10_content()
                                .map_err(|err| xml_error("styles.xml", err))?,
                        );
                    }
                }
            }
            Event::CData(text) => {
                if state.unsupported_depth == 0 {
                    if let Some(active) = state.active_text.as_mut() {
                        active.text.push_str(
                            &text
                                .xml10_content()
                                .map_err(|err| xml_error("styles.xml", err))?,
                        );
                    }
                }
            }
            Event::GeneralRef(reference) => {
                if state.unsupported_depth == 0 {
                    if let Some(active) = state.active_text.as_mut() {
                        if let Some(text) = decode_general_ref(
                            &reference
                                .xml10_content()
                                .map_err(|err| xml_error("styles.xml", err))?,
                        ) {
                            active.text.push_str(&text);
                        }
                    }
                }
            }
            Event::DocType(_) => {
                return Err(OdtError::XmlEntityDeclaration {
                    name: "styles.xml".to_string(),
                })
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(state.finish())
}

const PRIVATE_REGION_NAMESPACE: Namespace<'static> = Namespace(b"urn:900labs:900word:metadata");
const WRITER_EXTENSION_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0");

fn parse_odf_boolean(value: &str) -> Option<bool> {
    match value.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn style_xml_attribute(
    start: &BytesStart<'_>,
    resolver: &quick_xml::name::NamespaceResolver,
    namespace: Namespace<'_>,
    name: &[u8],
) -> Result<Option<String>, OdtError> {
    let mut value = None;
    for attribute in start.attributes().with_checks(true) {
        let attribute = attribute.map_err(|err| xml_error("styles.xml", err))?;
        let (actual, local) = resolver.resolve_attribute(attribute.key);
        if actual == ResolveResult::Bound(namespace) && local.as_ref() == name {
            if value.is_some() {
                return Err(xml_error("styles.xml", "duplicate styles.xml attribute"));
            }
            value = Some(
                attribute
                    .decoded_and_normalized_value(XmlVersion::Implicit1_0, start.decoder())
                    .map_err(|err| xml_error("styles.xml", err))?
                    .into_owned(),
            );
        }
    }
    Ok(value)
}

#[derive(Debug, Default)]
struct PageRegionParseState {
    layout_name: Option<String>,
    regions: PageRegions,
    different_first_page_setting: Option<bool>,
    different_even_pages_setting: Option<bool>,
    warnings: Vec<DocumentWarning>,
    date_styles: DateStyleMatches,
    in_master_styles: bool,
    in_master_page: bool,
    seen_master_page: bool,
    unsupported_master_pages: bool,
    seen_regions: BTreeSet<&'static str>,
    visible_overrides: BTreeSet<&'static str>,
    hidden_first_regions: BTreeSet<&'static str>,
    active_region: Option<PageRegionKind>,
    active_blank_region: bool,
    active_text: Option<ActiveText>,
    unsupported_depth: usize,
    warned_regions: BTreeSet<&'static str>,
}

impl PageRegionParseState {
    fn begin_element(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
        depth: usize,
        empty: bool,
    ) -> Result<(), OdtError> {
        let (namespace, name) = resolver.resolve_element(start.name());
        match depth {
            1 if namespace == ResolveResult::Bound(OFFICE_NAMESPACE)
                && name.as_ref() == b"master-styles" =>
            {
                self.in_master_styles = !empty;
            }
            2 if self.in_master_styles
                && namespace == ResolveResult::Bound(STYLE_NAMESPACE)
                && name.as_ref() == b"master-page" =>
            {
                if self.seen_master_page {
                    self.unsupported_master_pages = true;
                } else {
                    self.seen_master_page = true;
                    self.layout_name =
                        style_xml_attribute(start, resolver, STYLE_NAMESPACE, b"page-layout-name")?;
                    self.in_master_page = !empty;
                    self.different_first_page_setting = style_xml_attribute(
                        start,
                        resolver,
                        PRIVATE_REGION_NAMESPACE,
                        b"different-first-page",
                    )?
                    .and_then(|value| parse_odf_boolean(&value));
                    self.different_even_pages_setting = style_xml_attribute(
                        start,
                        resolver,
                        PRIVATE_REGION_NAMESPACE,
                        b"different-even-pages",
                    )?
                    .and_then(|value| parse_odf_boolean(&value));
                    if let Some(next) =
                        style_xml_attribute(start, resolver, STYLE_NAMESPACE, b"next-style-name")?
                    {
                        let name = style_xml_attribute(start, resolver, STYLE_NAMESPACE, b"name")?;
                        self.unsupported_master_pages =
                            !next.is_empty() && Some(next.as_str()) != name.as_deref();
                    }
                }
            }
            3 if self.in_master_page => self.open_region(start, resolver, namespace, empty)?,
            4.. if self.active_region.is_some() => {
                if empty {
                    self.empty(start)?;
                } else {
                    self.start(start)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn end_element(&mut self, name: &[u8], depth: usize) {
        match depth {
            1 => self.in_master_styles = false,
            2 => self.in_master_page = false,
            3 => self.finish_region(),
            _ if self.active_region.is_some() => self.end(name),
            _ => {}
        }
    }

    fn open_region(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
        namespace: ResolveResult<'_>,
        empty: bool,
    ) -> Result<(), OdtError> {
        let private = namespace == ResolveResult::Bound(PRIVATE_REGION_NAMESPACE);
        let style = namespace == ResolveResult::Bound(STYLE_NAMESPACE);
        let writer = namespace == ResolveResult::Bound(WRITER_EXTENSION_NAMESPACE);
        let kind = match start.local_name().as_ref() {
            b"header" if style => PageRegionKind::Header,
            b"footer" if style => PageRegionKind::Footer,
            b"header-left" if style || private => PageRegionKind::EvenHeader,
            b"footer-left" if style || private => PageRegionKind::EvenFooter,
            b"header-first" if style || private || writer => PageRegionKind::FirstHeader,
            b"footer-first" if style || private || writer => PageRegionKind::FirstFooter,
            _ => return Ok(()),
        };
        let label = page_region_label(kind);
        if !self.seen_regions.insert(label) {
            self.mark_region_read_only(kind);
            return Ok(());
        }

        let displayed = if private {
            false
        } else if let Some(value) =
            style_xml_attribute(start, resolver, STYLE_NAMESPACE, b"display")?
        {
            let Some(display) = parse_odf_boolean(&value) else {
                self.mark_region_read_only(kind);
                return Ok(());
            };
            display
        } else {
            true
        };
        if displayed {
            self.visible_overrides.insert(label);
        } else if !private
            && matches!(
                kind,
                PageRegionKind::FirstHeader | PageRegionKind::FirstFooter
            )
        {
            self.hidden_first_regions.insert(label);
        }
        let alternate = !matches!(kind, PageRegionKind::Header | PageRegionKind::Footer);
        if !empty && (displayed || alternate) {
            self.active_region = Some(kind);
            self.active_blank_region =
                style_xml_attribute(start, resolver, PRIVATE_REGION_NAMESPACE, b"blank-region")?
                    .as_deref()
                    .and_then(parse_odf_boolean)
                    .unwrap_or(false);
        }
        Ok(())
    }

    fn finish_region(&mut self) {
        let blank_carrier = std::mem::take(&mut self.active_blank_region);
        let Some(kind) = self.active_region.take() else {
            return;
        };
        let external = self.different_first_page_setting.is_none()
            && self.different_even_pages_setting.is_none();
        let region = self.regions.region_mut(kind);
        if (blank_carrier || external)
            && !region.read_only
            && matches!(
                region.blocks.as_slice(),
                [PageRegionBlock::Paragraph(paragraph)] if paragraph.inlines.is_empty()
            )
        {
            region.blocks.clear();
        }
    }

    fn resolve_overrides(
        &mut self,
        setting: Option<bool>,
        slots: [(PageRegionKind, PageRegionKind); 2],
    ) -> bool {
        let enabled = setting.unwrap_or_else(|| {
            slots
                .iter()
                .any(|(slot, _)| self.visible_overrides.contains(page_region_label(*slot)))
        });
        if enabled {
            for (slot, regular) in slots {
                let label = page_region_label(slot);
                // Older native saves omitted blank slots under an explicit setting.
                if self.visible_overrides.contains(label)
                    || (setting == Some(true) && !self.seen_regions.contains(label))
                {
                    continue;
                }
                let mut fallback = self.regions.region(regular).clone();
                let hidden = self.regions.region(slot);
                if hidden.has_content() || hidden.read_only {
                    self.mark_region_read_only(slot);
                    fallback.read_only = true;
                }
                *self.regions.region_mut(slot) = fallback;
            }
        }
        enabled
    }

    fn finish(mut self) -> ParsedPageRegions {
        use PageRegionKind::*;

        self.regions.different_first_page = self.resolve_overrides(
            self.different_first_page_setting,
            [(FirstHeader, Header), (FirstFooter, Footer)],
        );
        self.regions.different_even_pages = self.resolve_overrides(
            self.different_even_pages_setting,
            [(EvenHeader, Header), (EvenFooter, Footer)],
        );
        for (first, regular, even) in [
            (FirstHeader, Header, EvenHeader),
            (FirstFooter, Footer, EvenFooter),
        ] {
            // Writer can suppress the entire family on a display=false first slot.
            if self.hidden_first_regions.contains(page_region_label(first))
                && (self.regions.region(regular).has_content()
                    || (self.regions.different_even_pages
                        && self.regions.region(even).has_content()))
            {
                self.mark_region_read_only(first);
                self.regions.region_mut(regular).read_only = true;
                self.regions.region_mut(even).read_only = true;
            }
        }
        if self.unsupported_master_pages {
            self.warn(
                "odt_unsupported_master_pages",
                "Only the first ODT master page was imported. Page regions are read-only.",
            );
            for kind in [
                Header,
                Footer,
                FirstHeader,
                FirstFooter,
                EvenHeader,
                EvenFooter,
            ] {
                self.regions.region_mut(kind).read_only = true;
            }
        }
        ParsedPageRegions {
            layout_name: self.layout_name,
            regions: self.regions,
            warnings: self.warnings,
        }
    }

    fn start(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        if self.unsupported_depth > 0 {
            self.unsupported_depth += 1;
            return Ok(());
        }

        match local_name(start.name().as_ref()) {
            b"p" if self.active_text.is_none() => {
                self.active_text = Some(ActiveText::paragraph(
                    StyleId::from("body"),
                    ParagraphFormat::default(),
                    None,
                ));
            }
            b"span" if self.active_text.is_some() => {
                if let Some(active) = self.active_text.as_mut() {
                    active.flush();
                    let style_name = attr_value(start, b"style-name")?;
                    if let Some(style_name) = style_name.as_deref() {
                        if !is_supported_generated_text_style(style_name) {
                            self.mark_active_region_read_only();
                            self.unsupported_depth = 1;
                            return Ok(());
                        }
                    }
                    let marks = style_name
                        .as_deref()
                        .map(marks_from_text_style)
                        .unwrap_or_default();
                    let inline_style = style_name
                        .as_deref()
                        .map(inline_style_from_text_style)
                        .unwrap_or_default();
                    active.mark_stack.push(marks);
                    active.style_stack.push(inline_style);
                }
            }
            b"a" if self.active_text.is_some() => {
                let href = attr_value(start, b"href")?;
                let sanitized = href.as_deref().and_then(sanitize_text_href);
                if href.is_some() && sanitized.is_none() {
                    self.warn(
                        "odt_header_footer_unsafe_link",
                        "Unsafe header/footer link was stripped during import",
                    );
                }
                if let Some(active) = self.active_text.as_mut() {
                    active.flush();
                    active.link_stack.push(sanitized);
                }
            }
            b"page-number" => self.start_page_field(PageField::PageNumber),
            b"page-count" => self.start_page_field(PageField::PageCount),
            b"date" => {
                if let Some(field) = parse_date_field(start, &self.date_styles, &mut self.warnings)?
                {
                    self.start_page_field(field);
                }
            }
            _ if self.active_region.is_some() => {
                self.mark_active_region_read_only();
                self.unsupported_depth = 1;
            }
            _ => {}
        }
        Ok(())
    }

    fn empty(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        if self.unsupported_depth > 0 {
            return Ok(());
        }

        match local_name(start.name().as_ref()) {
            b"p" if self.active_text.is_none() => {
                self.start(start)?;
                self.finish_paragraph();
            }
            b"s" => {
                if let Some(active) = self.active_text.as_mut() {
                    let count = attr_value(start, b"c")?
                        .and_then(|value| value.parse::<usize>().ok())
                        .unwrap_or(1);
                    active.text.push_str(&" ".repeat(count.min(1000)));
                }
            }
            b"line-break" => {
                if let Some(active) = self.active_text.as_mut() {
                    active.text.push('\n');
                }
            }
            b"page-number" => self.push_page_field(PageField::PageNumber),
            b"page-count" => self.push_page_field(PageField::PageCount),
            b"date" => {
                if let Some(field) = parse_date_field(start, &self.date_styles, &mut self.warnings)?
                {
                    self.push_page_field(field);
                }
            }
            _ if self.active_region.is_some() => self.mark_active_region_read_only(),
            _ => {}
        }
        Ok(())
    }

    fn end(&mut self, name: &[u8]) {
        if self.unsupported_depth > 0 {
            self.unsupported_depth -= 1;
            return;
        }

        match local_name(name) {
            b"p" => self.finish_paragraph(),
            b"span" => {
                if let Some(active) = self.active_text.as_mut() {
                    active.flush();
                    active.mark_stack.pop();
                    active.style_stack.pop();
                    active.tracked_change_stack.pop();
                }
            }
            b"a" => {
                if let Some(active) = self.active_text.as_mut() {
                    active.flush();
                    active.link_stack.pop();
                }
            }
            _ => {}
        }
    }

    fn start_page_field(&mut self, field: PageField) {
        self.push_page_field(field);
        self.unsupported_depth = 1;
    }

    fn push_page_field(&mut self, field: PageField) {
        if let Some(active) = self.active_text.as_mut() {
            active.push_field(field);
        }
    }

    fn finish_paragraph(&mut self) {
        let (Some(region), Some(mut active)) = (self.active_region, self.active_text.take()) else {
            return;
        };
        active.flush();
        self.regions
            .region_mut(region)
            .blocks
            .push(PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: active.inlines,
            }));
    }

    fn mark_active_region_read_only(&mut self) {
        if let Some(region) = self.active_region {
            self.mark_region_read_only(region);
        }
    }

    fn mark_region_read_only(&mut self, region: PageRegionKind) {
        self.regions.region_mut(region).read_only = true;
        let label = page_region_label(region);
        if self.warned_regions.insert(label) {
            self.warn(
                "odt_header_footer_unsupported",
                "Unsupported header/footer content was imported as read-only",
            );
        }
    }

    fn warn(&mut self, code: &str, message: &str) {
        self.warnings.push(DocumentWarning {
            code: code.to_string(),
            message: message.to_string(),
        });
    }
}

fn page_region_label(region: PageRegionKind) -> &'static str {
    match region {
        PageRegionKind::Header => "header",
        PageRegionKind::Footer => "footer",
        PageRegionKind::FirstHeader => "first_header",
        PageRegionKind::FirstFooter => "first_footer",
        PageRegionKind::EvenHeader => "even_header",
        PageRegionKind::EvenFooter => "even_footer",
    }
}

#[derive(Debug)]
struct ParseState<'a> {
    blocks: Vec<Block>,
    saw_native_toc: bool,
    native_toc: Option<toc::Candidate>,
    in_native_toc_body: bool,
    contexts: Vec<ParseContext>,
    active_text: Option<ActiveText>,
    direct_body_child: bool,
    active_frame: Option<ImageFrame>,
    image_styles: ImageStyles,
    active_style_name: Option<String>,
    active_table_style: bool,
    styles: BTreeMap<StyleId, Style>,
    assets: BTreeMap<String, AssetRef>,
    asset_payloads: &'a BTreeMap<String, AssetPayload>,
    comments: BTreeMap<String, CommentThread>,
    lists: BTreeMap<String, ListDefinition>,
    table_column_styles: table_widths::ColumnStyles,
    text_styles: text_styles::TextStyles,
    page: PageSetup,
    track_changes: TrackChangesState,
    revisions: revisions::Revisions,
    notes: BTreeMap<String, Note>,
    warnings: Vec<DocumentWarning>,
    date_styles: DateStyleMatches,
    page_break_styles: BTreeMap<String, PageBreakStyle>,
    legacy_soft_page_breaks: bool,
    last_break_after: bool,
    unsupported_elements: BTreeSet<String>,
    unsupported_depth: usize,
    list_counter: usize,
    writer_list_styles: BTreeMap<String, bool>,
    active_writer_list_style: Option<WriterListStyle>,
    active_annotation: Option<AnnotationParse>,
    annotation_depth: usize,
    imported_comment_counter: usize,
    annotation_ids: AnnotationIds,
    annotation_ranges: Vec<(String, String)>,
    active_note: Option<NoteParse>,
    note_depth: usize,
    writer_note_ids: BTreeSet<String>,
}

impl<'a> ParseState<'a> {
    fn new(
        asset_payloads: &'a BTreeMap<String, AssetPayload>,
        annotation_ids: AnnotationIds,
        date_styles: DateStyleMatches,
        page_break_styles: BTreeMap<String, PageBreakStyle>,
        legacy_soft_page_breaks: bool,
        style_indexes: ContentStyleIndexes,
    ) -> Self {
        Self {
            blocks: Vec::new(),
            saw_native_toc: false,
            native_toc: None,
            in_native_toc_body: false,
            contexts: Vec::new(),
            active_text: None,
            direct_body_child: false,
            active_frame: None,
            image_styles: style_indexes.image_styles,
            active_style_name: None,
            active_table_style: false,
            styles: Document::new_untitled().styles,
            assets: BTreeMap::new(),
            asset_payloads,
            comments: BTreeMap::new(),
            lists: Document::new_untitled().lists,
            table_column_styles: style_indexes.table_column_styles,
            text_styles: style_indexes.text_styles,
            page: PageSetup::default(),
            track_changes: TrackChangesState::default(),
            revisions: revisions::Revisions::default(),
            notes: BTreeMap::new(),
            warnings: Vec::new(),
            date_styles,
            page_break_styles,
            legacy_soft_page_breaks,
            last_break_after: false,
            unsupported_elements: BTreeSet::new(),
            unsupported_depth: 0,
            list_counter: 0,
            writer_list_styles: BTreeMap::new(),
            active_writer_list_style: None,
            active_annotation: None,
            annotation_depth: 0,
            imported_comment_counter: 0,
            annotation_ids,
            annotation_ranges: Vec::new(),
            active_note: None,
            note_depth: 0,
            writer_note_ids: BTreeSet::new(),
        }
    }

    fn start(
        &mut self,
        start: &BytesStart<'_>,
        position: u64,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        if self.unsupported_depth > 0 {
            self.unsupported_depth += 1;
            return Ok(());
        }
        if let Some(note) = self.active_note.as_mut() {
            self.note_depth += 1;
            note.element(start, resolver, self.note_depth, false)?;
            return Ok(());
        }
        if self.active_frame.is_some() {
            return self.read_frame_child(start, resolver, false);
        }
        if self.omit_hidden_section(start)? {
            self.unsupported_depth = 1;
            return Ok(());
        }

        if self.active_annotation.is_some() {
            self.annotation_depth += 1;
            if let Some(annotation) = self.active_annotation.as_mut() {
                annotation.start(start)?;
            }
            return Ok(());
        }

        match local_name(start.name().as_ref()) {
            b"text" => self.read_track_changes_state(start)?,
            b"tracked-changes"
                if resolver.resolve_element(start.name()).0
                    == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE) =>
            {
                self.unsupported_depth = 1;
            }
            b"change-start" | b"change-end" | b"change"
                if resolver.resolve_element(start.name()).0
                    == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE) =>
            {
                self.warn_unsupported_revision();
                self.unsupported_depth = 1;
            }
            b"document-content" | b"automatic-styles" | b"body" => {}
            b"section" => self.flatten_section(),
            b"p" => self.start_paragraph(start, resolver)?,
            b"h" => self.start_heading(start)?,
            b"soft-page-break" => {
                self.read_soft_page_break();
                self.unsupported_depth = 1;
            }
            b"span" => self.start_span(start, resolver)?,
            b"a" => self.start_link(start)?,
            b"note" if is_odf_note_markup(start, resolver) => self.start_note(start, resolver)?,
            b"annotation" => self.start_annotation(start, position)?,
            b"annotation-end" => self.end_annotation_anchor(start, position)?,
            b"page-number" => self.start_page_field(PageField::PageNumber),
            b"page-count" => self.start_page_field(PageField::PageCount),
            b"date" => {
                if let Some(field) = parse_date_field(start, &self.date_styles, &mut self.warnings)?
                {
                    self.start_page_field(field);
                }
            }
            b"date-style"
                if self.date_styles.writer_definition_ends.contains(&position)
                    || is_native_date_style(start)? =>
            {
                self.unsupported_depth = 1;
            }
            b"list" => self.start_list(start)?,
            b"list-item" => self.start_list_item(start)?,
            b"table" => {
                let column_widths = match attr_value_exact(start, b"word900:column-widths")? {
                    Some(value) => match parse_table_column_widths_metadata(&value) {
                        Some(widths) => widths,
                        None => {
                            self.warn(
                                "odt_invalid_table_column_widths",
                                "Unsupported 900Word table column width metadata was ignored",
                            );
                            Vec::new()
                        }
                    },
                    None => Vec::new(),
                };
                self.contexts.push(ParseContext::Table {
                    column_widths,
                    declarations: table_widths::ColumnDeclarations::default(),
                    rows: Vec::new(),
                });
            }
            b"table-row" => self.start_table_row(start)?,
            b"table-cell" => self.start_table_cell(start)?,
            b"table-column" => self.read_table_column(start)?,
            name if unsupported_table_structure(name) => {
                self.mark_table_columns_complex();
                self.warn_unsupported_element(name);
                self.unsupported_depth = 1;
            }
            b"style" => self.start_style(start, resolver)?,
            b"page-layout" => {}
            b"page-layout-properties" => self.read_page_layout_properties(start)?,
            b"paragraph-properties" => self.read_paragraph_style_properties(start)?,
            b"text-properties" | b"table-column-properties" => {}
            b"list-style" => self.start_writer_list_style(start)?,
            b"list-level-style-number" => self.record_writer_list_level(start, true)?,
            b"list-level-style-bullet" | b"list-level-style-image" => {
                self.record_writer_list_level(start, false)?;
            }
            b"list-level-properties" => self.unsupported_depth = 1,
            b"frame" => self.start_frame(start, resolver)?,
            unknown => {
                self.warn_unsupported_element(unknown);
                self.unsupported_depth = 1;
            }
        }
        Ok(())
    }

    fn empty(
        &mut self,
        start: &BytesStart<'_>,
        position: u64,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        if self.unsupported_depth > 0 {
            return Ok(());
        }
        if let Some(note) = self.active_note.as_mut() {
            note.element(start, resolver, self.note_depth + 1, true)?;
            return Ok(());
        }
        if self.active_frame.is_some() {
            return self.read_frame_child(start, resolver, true);
        }
        if self.omit_hidden_section(start)? {
            return Ok(());
        }

        if let Some(annotation) = self.active_annotation.as_mut() {
            annotation.empty(start)?;
            return Ok(());
        }

        match local_name(start.name().as_ref()) {
            b"tracked-changes"
                if resolver.resolve_element(start.name()).0
                    == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE) => {}
            b"change-start" | b"change-end" | b"change"
                if resolver.resolve_element(start.name()).0
                    == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE) =>
            {
                self.read_revision_marker(position);
            }
            b"tab"
                if resolver.resolve_element(start.name()).0
                    == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE) =>
            {
                if let Some(active) = self.active_text.as_mut() {
                    active.text.push('\t');
                }
            }
            b"s" => {
                if let Some(active) = self.active_text.as_mut() {
                    let count = attr_value(start, b"c")?
                        .and_then(|value| value.parse::<usize>().ok())
                        .unwrap_or(1);
                    active.text.push_str(&" ".repeat(count.min(1000)));
                }
            }
            b"line-break" => {
                if let Some(active) = self.active_text.as_mut() {
                    if active.text.is_empty()
                        && active.inlines.is_empty()
                        && active.embedded_blocks.len() == 1
                        && resolver.resolve_element(start.name()).0
                            == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE)
                    {
                        active.image_caption_follows_frame = true;
                    }
                    active.text.push('\n');
                }
            }
            b"bookmark" | b"bookmark-start" => self.read_inline_bookmark_id(start, resolver)?,
            b"bookmark-end" => {}
            b"p" if self.active_text.is_none() => {
                self.start_paragraph(start, resolver)?;
                self.finish_text_block();
            }
            b"h" if self.active_text.is_none() => {
                self.start_heading(start)?;
                self.finish_text_block();
            }
            b"section" => self.flatten_section(),
            b"note" if is_odf_note_markup(start, resolver) => {
                self.start_note(start, resolver)?;
                self.finish_note();
            }
            b"annotation" => self.start_and_finish_empty_annotation(start, position)?,
            b"annotation-end" => self.end_annotation_anchor(start, position)?,
            b"soft-page-break" => self.read_soft_page_break(),
            b"page-number" => self.push_page_field(PageField::PageNumber),
            b"page-count" => self.push_page_field(PageField::PageCount),
            b"date" => {
                if let Some(field) = parse_date_field(start, &self.date_styles, &mut self.warnings)?
                {
                    self.push_page_field(field);
                }
            }
            b"date-style" if is_native_date_style(start)? => {}
            b"frame" => {
                self.start_frame(start, resolver)?;
                self.finish_frame();
            }
            b"style" => {
                self.start_style(start, resolver)?;
                self.finish_style();
            }
            b"page-layout" => {}
            b"page-layout-properties" => self.read_page_layout_properties(start)?,
            b"document-content"
            | b"automatic-styles"
            | b"body"
            | b"text-properties"
            | b"list-level-properties" => {}
            b"list-style" => {
                self.start_writer_list_style(start)?;
                self.finish_writer_list_style();
            }
            b"list-level-style-number" => self.record_writer_list_level(start, true)?,
            b"list-level-style-bullet" | b"list-level-style-image" => {
                self.record_writer_list_level(start, false)?;
            }
            b"paragraph-properties" => self.read_paragraph_style_properties(start)?,
            b"graphic-properties"
                if self.active_text.is_none()
                    && image_styles::neutral_graphic_properties(start, resolver)? => {}
            b"tab-stops"
                if toc::neutral_writer_index_tabs(
                    start,
                    resolver,
                    self.active_style_name
                        .as_ref()
                        .and_then(|style| self.page_break_styles.get(style))
                        .and_then(|style| style.parent.as_deref()),
                )? => {}
            b"table-column-properties" => {}
            b"table-properties"
                if self.active_table_style
                    && table_widths::is_neutral_table_properties(start, resolver)? => {}
            b"table-column" => self.read_table_column(start)?,
            name if unsupported_table_structure(name)
                || matches!(name, b"table-row" | b"table-cell") =>
            {
                self.mark_table_columns_complex();
                self.warn_unsupported_element(name);
            }
            b"text" => self.read_track_changes_state(start)?,
            unknown => self.warn_unsupported_element(unknown),
        }
        Ok(())
    }

    fn end(&mut self, name: &[u8]) -> Result<(), OdtError> {
        if self.unsupported_depth > 0 {
            self.unsupported_depth -= 1;
            return Ok(());
        }

        if let Some(note) = self.active_note.as_mut() {
            if self.note_depth == 1 {
                self.finish_note();
            } else {
                note.end(self.note_depth);
                self.note_depth -= 1;
            }
            return Ok(());
        }
        if let Some(frame) = self.active_frame.as_mut() {
            if frame.depth == 0 {
                self.finish_frame();
            } else {
                frame.depth -= 1;
                if frame.depth == 0 {
                    frame.capture_alt = None;
                }
            }
            return Ok(());
        }

        if self.active_annotation.is_some() {
            let local = local_name(name);
            if let Some(annotation) = self.active_annotation.as_mut() {
                annotation.end(local);
            }
            if local == b"annotation" && self.annotation_depth == 1 {
                self.finish_annotation_anchor();
            } else {
                self.annotation_depth = self.annotation_depth.saturating_sub(1);
            }
            return Ok(());
        }

        match local_name(name) {
            b"p" | b"h" => self.finish_text_block(),
            b"span" => {
                if let Some(active) = self.active_text.as_mut() {
                    active.flush();
                    active.mark_stack.pop();
                    active.style_stack.pop();
                    active.tracked_change_stack.pop();
                }
            }
            b"a" => {
                if let Some(active) = self.active_text.as_mut() {
                    active.flush();
                    active.link_stack.pop();
                }
            }
            b"annotation-end" => {}
            b"list-style" => self.finish_writer_list_style(),
            b"list-item" => self.finish_list_item(),
            b"list" => self.finish_list(),
            b"table-cell" => self.finish_table_cell(),
            b"table-row" => self.finish_table_row(),
            b"table" => self.finish_table(),
            b"style" => self.finish_style(),
            _ => {}
        }
        Ok(())
    }

    fn start_style(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        self.finish_style();
        let Some(family) = attr_value(start, b"family")? else {
            return Ok(());
        };
        if family == "table" {
            self.active_table_style = resolver.resolve_element(start.name()).0
                == ResolveResult::Bound(STYLE_NAMESPACE)
                && style_xml_attribute(start, resolver, STYLE_NAMESPACE, b"family")?.as_deref()
                    == Some("table");
        }
        if family != "paragraph" {
            return Ok(());
        }

        let Some(style_name) = attr_value(start, b"name")? else {
            return Ok(());
        };
        if is_image_paragraph_style(&style_name) {
            return Ok(());
        }
        if !safe_style_name(&style_name) {
            self.warn(
                "odt_unsafe_style_name",
                "Unsafe paragraph style name was ignored during import",
            );
            return Ok(());
        }

        let display_name =
            attr_value(start, b"display-name")?.unwrap_or_else(|| style_name.clone());
        self.active_style_name = Some(style_name.clone());
        self.styles.insert(
            StyleId::from(style_name.as_str()),
            Style {
                id: StyleId::from(style_name.as_str()),
                name: display_name,
                kind: StyleKind::Paragraph,
                parent: None,
                properties: Default::default(),
            },
        );
        Ok(())
    }

    fn finish_style(&mut self) {
        self.active_style_name = None;
        self.active_table_style = false;
    }

    fn read_table_column(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        let style_name = attr_value(start, b"style-name")?;
        if let Some(ParseContext::Table {
            declarations, rows, ..
        }) = self.contexts.last_mut()
        {
            let repeated = attr_value(start, b"number-columns-repeated")?;
            declarations.record(
                &self.table_column_styles,
                style_name.as_deref(),
                repeated.as_deref(),
            );
            if !rows.is_empty()
                || !matches!(
                    attr_value(start, b"visibility")?.as_deref(),
                    None | Some("visible")
                )
            {
                declarations.set_complex();
            }
        } else if style_name.is_some() {
            self.warn_unsupported_table_columns();
        }
        Ok(())
    }

    fn start_table_row(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        if !single_table_count(start, b"number-rows-repeated")? {
            self.mark_table_columns_complex();
        }
        self.contexts
            .push(ParseContext::TableRow { cells: Vec::new() });
        Ok(())
    }

    fn start_table_cell(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        if !single_table_count(start, b"number-columns-repeated")?
            || !single_table_count(start, b"number-columns-spanned")?
            || !single_table_count(start, b"number-rows-spanned")?
        {
            self.mark_table_columns_complex();
        }
        self.contexts.push(ParseContext::TableCell {
            presentation: parse_table_cell_presentation(start)?,
            blocks: Vec::new(),
        });
        Ok(())
    }

    fn mark_table_columns_complex(&mut self) {
        for context in self.contexts.iter_mut().rev() {
            if let ParseContext::Table { declarations, .. } = context {
                declarations.set_complex();
                break;
            }
        }
    }

    fn warn_unsupported_table_columns(&mut self) {
        self.warn_once(
            "odt_table_column_formatting_flattened",
            "External table column formatting was omitted during import",
        );
    }

    fn read_paragraph_style_properties(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        let Some(style_name) = self.active_style_name.clone() else {
            return Ok(());
        };

        let mut format = self
            .styles
            .get(&StyleId::from(style_name.as_str()))
            .and_then(|style| style.properties.paragraph.clone())
            .unwrap_or_default();

        if let Some(value) = attr_value(start, b"text-align")? {
            format.alignment = match value.as_str() {
                "left" => Some(ParagraphAlignment::Left),
                "center" => Some(ParagraphAlignment::Center),
                "right" => Some(ParagraphAlignment::Right),
                "justify" => Some(ParagraphAlignment::Justify),
                _ => format.alignment,
            };
        }
        if let Some(value) = attr_value(start, b"line-height")? {
            if let Some(per_mille) = parse_line_height_per_mille(&value) {
                format.line_spacing_per_mille = Some(per_mille);
            }
        }
        if let Some(value) = attr_value(start, b"margin-top")? {
            if let Some(mm) = parse_paragraph_mm_attr(&value) {
                format.spacing_before_mm = Some(mm);
            }
        }
        if let Some(value) = attr_value(start, b"margin-bottom")? {
            if let Some(mm) = parse_paragraph_mm_attr(&value) {
                format.spacing_after_mm = Some(mm);
            }
        }
        if let Some(value) = attr_value(start, b"margin-left")? {
            if let Some(mm) = parse_paragraph_mm_attr(&value) {
                format.indent_start_mm = Some(mm);
            }
        }
        if let Some(value) = attr_value(start, b"margin-right")? {
            if let Some(mm) = parse_paragraph_mm_attr(&value) {
                format.indent_end_mm = Some(mm);
            }
        }
        if let Some(value) = attr_value(start, b"text-indent")? {
            if let Some(mm) = parse_signed_mm_attr(&value) {
                format.first_line_indent_mm = Some(mm);
            }
        }

        if let Some(style) = self.styles.get_mut(&StyleId::from(style_name.as_str())) {
            style.properties.paragraph = Some(format);
        }
        Ok(())
    }

    fn read_page_layout_properties(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        let mut page = self.page.clone();
        if let Some(value) = attr_value(start, b"page-width")? {
            if let Some(mm) = parse_mm_attr(&value) {
                page.width_mm = mm;
            }
        }
        if let Some(value) = attr_value(start, b"page-height")? {
            if let Some(mm) = parse_mm_attr(&value) {
                page.height_mm = mm;
            }
        }
        if let Some(value) = attr_value(start, b"margin-top")? {
            if let Some(mm) = parse_mm_attr(&value) {
                page.margin_top_mm = mm;
            }
        }
        if let Some(value) = attr_value(start, b"margin-right")? {
            if let Some(mm) = parse_mm_attr(&value) {
                page.margin_right_mm = mm;
            }
        }
        if let Some(value) = attr_value(start, b"margin-bottom")? {
            if let Some(mm) = parse_mm_attr(&value) {
                page.margin_bottom_mm = mm;
            }
        }
        if let Some(value) = attr_value(start, b"margin-left")? {
            if let Some(mm) = parse_mm_attr(&value) {
                page.margin_left_mm = mm;
            }
        }

        match page.validate() {
            Ok(()) => self.page = page,
            Err(_) => self.warn(
                "odt_invalid_page_layout",
                "Invalid ODT page layout was ignored during import",
            ),
        }
        Ok(())
    }

    fn read_track_changes_state(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        if self.revisions.recording.is_none()
            && attr_value_exact(start, b"word900:track-changes-recording")?.as_deref()
                == Some("true")
        {
            self.track_changes.recording = true;
        }
        if start.name().as_ref() == b"office:text"
            && matches!(
                attr_value_exact(start, b"text:use-soft-page-breaks")?.as_deref(),
                Some("true" | "1")
            )
        {
            self.legacy_soft_page_breaks = false;
        }
        Ok(())
    }

    fn warn_unsupported_revision(&mut self) {
        self.warn_once(
            "odt_unsupported_tracked_change",
            "An unsupported or ambiguous ODT tracked change was omitted during import",
        );
    }

    fn read_revision_marker(&mut self, position: u64) {
        let Some(marker) = self.revisions.markers.remove(&position) else {
            self.warn_unsupported_revision();
            return;
        };
        let Some(active) = self.active_text.as_mut() else {
            self.warn_unsupported_revision();
            return;
        };
        active.flush();
        match marker {
            revisions::Marker::Begin(change) => active.standard_tracked_change = Some(change),
            revisions::Marker::End => active.standard_tracked_change = None,
            revisions::Marker::Deletion(inlines) => active.inlines.extend(inlines),
        }
    }

    fn read_soft_page_break(&mut self) {
        if self.legacy_soft_page_breaks {
            if self.active_text.is_none() {
                self.push_block(Block::PageBreak);
            } else {
                self.warn_once(
                    "odt_inline_page_break",
                    "Inline page break was ignored during import",
                );
            }
        }
    }

    fn text_page_breaks<'b>(&'b self, mut style_name: Option<&'b str>) -> TextPageBreaks {
        let mut before = None;
        let mut after = None;
        let mut carrier = false;
        for _ in 0..MAX_PAGE_BREAK_STYLE_CHAIN {
            let Some(name) = style_name else { break };
            let Some(style) = self.page_break_styles.get(name) else {
                break;
            };
            before = before.or(style.before);
            after = after.or(style.after);
            carrier |= name == PAGE_BREAK_PARAGRAPH_STYLE;
            style_name = style.parent.as_deref();
        }
        if self.contexts.is_empty() || carrier {
            TextPageBreaks {
                before: before.unwrap_or(false),
                after: after.unwrap_or(false),
                carrier,
            }
        } else {
            TextPageBreaks::default()
        }
    }

    fn start_paragraph(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        if self.active_text.is_some() {
            self.warn(
                "odt_nested_paragraph",
                "Nested paragraph content was ignored",
            );
            return Ok(());
        }
        let style_name = attr_value(start, b"style-name")?;
        let page_breaks = self.text_page_breaks(style_name.as_deref());
        let (boundaries, unsupported) = revisions::ParagraphBoundaries::read(
            start,
            resolver,
            self.direct_body_child
                && !self.in_native_toc_body
                && resolver.resolve_element(start.name()).0
                    == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE),
        )?;
        if unsupported {
            self.warn_unsupported_revision();
        }
        if !self.in_native_toc_body
            && attr_value_exact(start, b"word900:block-type")?.as_deref()
                == Some("table-of-contents")
        {
            let title = attr_value_exact(start, b"word900:toc-title")?
                .map(|value| sanitize_toc_title(&value))
                .unwrap_or_else(|| "Contents".to_string());
            match attr_value_exact(start, b"word900:toc-entries")?
                .as_deref()
                .and_then(parse_toc_entries_metadata)
            {
                Some(entries) => {
                    if !boundaries.is_empty() {
                        self.warn_unsupported_revision();
                    }
                    let mut active = ActiveText::table_of_contents(title, entries);
                    active.page_breaks = page_breaks;
                    self.set_active_text(active);
                    return Ok(());
                }
                None => self.warn(
                    "odt_unsupported_toc_metadata",
                    "Unsupported 900Word table-of-contents metadata was imported as normal text",
                ),
            }
        }
        let (style, format) = paragraph_style_from_name(style_name.as_deref().unwrap_or("body"));
        let bookmark_id = self.read_bookmark_id(start)?;
        let display_style = if style == PAGE_BREAK_PARAGRAPH_STYLE {
            "body"
        } else {
            &style
        };
        let mut active = ActiveText::paragraph(StyleId::from(display_style), format, bookmark_id);
        active.revision_boundaries = boundaries;
        active.visible_image_caption = is_image_paragraph_style(&style)
            && attr_value_exact(start, b"word900:visible-caption")?.as_deref() == Some("true");
        if resolver.resolve_element(start.name()).0 == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE) {
            let image_style =
                style_xml_attribute(start, resolver, IMAGE_TEXT_NAMESPACE, b"style-name")?;
            if let Some(name) = image_style.as_deref() {
                active.named_image_caption = self.image_styles.is_caption_style(name);
                active.image_alignment = self.image_styles.alignment(name);
            }
        }
        active.page_breaks = page_breaks;
        self.set_active_text(active);
        Ok(())
    }

    fn start_heading(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        if self.active_text.is_some() {
            self.warn("odt_nested_heading", "Nested heading content was ignored");
            return Ok(());
        }
        let level = attr_value(start, b"outline-level")?
            .and_then(|value| value.parse::<u8>().ok())
            .unwrap_or(1)
            .clamp(1, 6);
        let bookmark_id = self.read_bookmark_id(start)?;
        let style_name = attr_value(start, b"style-name")?;
        let mut active = ActiveText::heading(level, bookmark_id);
        active.page_breaks = self.text_page_breaks(style_name.as_deref());
        self.set_active_text(active);
        Ok(())
    }

    fn set_active_text(&mut self, mut text: ActiveText) {
        for (_, id) in &self.annotation_ranges {
            text.push_comment_id(id.clone());
        }
        self.active_text = Some(text);
    }

    fn read_bookmark_id(&mut self, start: &BytesStart<'_>) -> Result<Option<String>, OdtError> {
        let name = match attr_value(start, b"bookmark-id")? {
            Some(value) => Some(value),
            None => attr_value(start, b"name")?,
        };
        let sanitized = name.as_deref().and_then(sanitize_bookmark_id);
        if name.is_some() && sanitized.is_none() {
            self.warn(
                "odt_unsafe_bookmark",
                "Unsafe bookmark name was stripped during import",
            );
        }
        Ok(sanitized)
    }

    fn read_inline_bookmark_id(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        let name = attr_value(start, b"name")?;
        if self
            .active_text
            .as_ref()
            .is_some_and(|active| matches!(active.kind, ActiveTextKind::Heading { .. }))
            && toc::is_writer_heading_marker(start, resolver)?
        {
            // Writer supplies a separate range for its generated index hyperlinks.
            return Ok(());
        }
        let sanitized = name.as_deref().and_then(sanitize_bookmark_id);
        if name.is_some() && sanitized.is_none() {
            self.warn(
                "odt_unsafe_bookmark",
                "Unsafe bookmark name was stripped during import",
            );
            return Ok(());
        }
        if let (Some(active), Some(bookmark_id)) = (self.active_text.as_mut(), sanitized) {
            active.set_bookmark_id(bookmark_id);
        }
        Ok(())
    }

    fn start_span(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        let style_name = attr_value(start, b"style-name")?;
        let tracked_change = self.read_tracked_change(start)?;
        let writer_name = if style_name.is_some()
            && resolver.resolve_element(start.name()).0
                == ResolveResult::Bound(IMAGE_TEXT_NAMESPACE)
        {
            style_xml_attribute(start, resolver, IMAGE_TEXT_NAMESPACE, b"style-name")?
        } else {
            None
        };
        let writer_style = writer_name
            .as_deref()
            .and_then(|name| self.text_styles.get(name));
        let unsupported = self.active_text.is_some()
            && writer_style.is_none()
            && writer_name
                .as_deref()
                .and_then(text_styles::writer_text_style_id)
                .is_some();
        if let Some(active) = self.active_text.as_mut() {
            active.flush();
            let (marks, inline_style) = if let Some(style) = writer_style {
                let marks = if style.bold {
                    vec![InlineMark::Bold]
                } else {
                    Vec::new()
                };
                (marks, style.inline.clone())
            } else {
                (
                    style_name
                        .as_deref()
                        .map(marks_from_text_style)
                        .unwrap_or_default(),
                    style_name
                        .as_deref()
                        .map(inline_style_from_text_style)
                        .unwrap_or_default(),
                )
            };
            active.mark_stack.push(marks);
            active.style_stack.push(inline_style);
            active.tracked_change_stack.push(tracked_change);
        }
        if unsupported {
            self.warn_once(
                "odt_unsupported_text_style",
                "An unsupported Writer character style was imported as visible text",
            );
        }
        Ok(())
    }

    fn read_tracked_change(
        &mut self,
        start: &BytesStart<'_>,
    ) -> Result<Option<TrackedChange>, OdtError> {
        let id = attr_value_exact(start, b"word900:change-id")?;
        let kind = attr_value_exact(start, b"word900:change-kind")?;
        if id.is_none() && kind.is_none() {
            return Ok(None);
        }
        let Some(id) = id.and_then(|value| validate_tracked_change_id(&value).ok()) else {
            self.warn(
                "odt_unsafe_tracked_change",
                "Unsafe tracked-change metadata was ignored during import",
            );
            return Ok(None);
        };
        let Some(kind) = kind.as_deref().and_then(parse_tracked_change_kind) else {
            self.warn(
                "odt_unsupported_tracked_change",
                "Unsupported tracked-change kind was ignored during import",
            );
            return Ok(None);
        };
        let created_at = match attr_value_exact(start, b"word900:change-created-at")?
            .and_then(|value| value.parse::<Timestamp>().ok())
        {
            Some(created_at) => created_at,
            None => {
                self.warn(
                    "odt_unsafe_tracked_change",
                    "Unsafe tracked-change metadata was ignored during import",
                );
                return Ok(None);
            }
        };
        let author =
            normalize_comment_author(attr_value_exact(start, b"word900:change-author")?.as_deref())
                .unwrap_or_else(|_| word_core::DEFAULT_TRACKED_CHANGE_AUTHOR.to_string());
        Ok(Some(TrackedChange {
            id,
            kind,
            author,
            created_at,
        }))
    }

    fn start_link(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        let href = attr_value(start, b"href")?;
        let sanitized = href.as_deref().and_then(sanitize_text_href);
        if href.is_some()
            && sanitized.is_none()
            && !(self.in_native_toc_body
                && href
                    .as_deref()
                    .and_then(|value| value.strip_prefix('#'))
                    .is_some_and(toc::writer_heading_alias))
        {
            self.warn(
                "odt_unsafe_link",
                "Unsafe text link was stripped during import",
            );
        }
        if let Some(active) = self.active_text.as_mut() {
            active.flush();
            active.link_stack.push(sanitized);
        }
        Ok(())
    }

    fn start_annotation(&mut self, start: &BytesStart<'_>, position: u64) -> Result<(), OdtError> {
        let name = attr_value(start, b"name")?
            .filter(|_| self.annotation_ids.range_markers.contains(&position));
        let native_id = attr_value_exact(start, b"word900:comment-id")?
            .and_then(|value| validate_comment_id(&value).ok());
        let resolved = attr_value_exact(start, b"word900:resolved")?.as_deref() == Some("true");
        self.active_annotation = Some(AnnotationParse::new(name, native_id, resolved));
        self.annotation_depth = 1;
        Ok(())
    }

    fn next_imported_comment_id(&mut self) -> String {
        loop {
            self.imported_comment_counter += 1;
            let candidate = format!("cmt-import-{}", self.imported_comment_counter);
            if !self.annotation_ids.reserved.contains(&candidate) {
                return candidate;
            }
        }
    }

    fn start_note(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        let odf_kind = odf_note_attribute(start, resolver, b"note-class")?
            .as_deref()
            .and_then(parse_note_kind);
        let word900_kind = attr_value_exact(start, b"word900:note-kind")?;
        let word900_id = attr_value_exact(start, b"word900:note-id")?;
        let (kind, identity) = if word900_kind.is_none() && word900_id.is_none() {
            let writer_id =
                odf_note_attribute(start, resolver, b"id")?.filter(|id| writer_note_id(id));
            let kind = odf_kind.filter(|_| writer_id.is_some());
            (kind, writer_id.map(NoteIdentity::Writer))
        } else {
            let kind = odf_kind
                .filter(|kind| word900_kind.as_deref().and_then(parse_note_kind) == Some(*kind));
            let identity = word900_id
                .as_deref()
                .and_then(|id| validate_note_id(id).ok())
                .map(NoteIdentity::Native);
            (kind, identity)
        };
        self.active_note = Some(NoteParse::new(identity, kind, odf_kind));
        self.note_depth = 1;
        Ok(())
    }

    fn finish_note(&mut self) {
        let Some(note) = self.active_note.take() else {
            return;
        };
        self.note_depth = 0;
        let Some(kind) = note.kind else {
            self.warn_once(
                "odt_unsupported_note",
                "Unsupported note type was imported as visible text",
            );
            self.push_visible_note_fallback(&note);
            return;
        };
        let Some(identity) = note.identity.as_ref() else {
            self.warn_once(
                "odt_unsafe_note",
                "Unsafe note metadata was imported as visible text",
            );
            self.push_visible_note_fallback(&note);
            return;
        };
        if note.unsupported_content
            || !note.seen_body
            || (matches!(identity, NoteIdentity::Writer(_)) && !note.seen_citation)
        {
            self.warn_once(
                "odt_unsupported_note_content",
                "Unsupported note content was imported as visible text",
            );
            self.push_visible_note_fallback(&note);
            return;
        }
        let label = match validate_note_label(&note.citation.value) {
            Ok(label) => label,
            Err(_) => (self.notes.len() + 1).to_string(),
        };
        let Some(body) = validate_note_body(&note.body.value)
            .ok()
            .filter(|_| !note.overflowed)
        else {
            self.warn_once(
                "odt_invalid_note",
                "Invalid note body was imported as visible text",
            );
            self.push_visible_note_fallback(&note);
            return;
        };
        if self.notes.len() >= word_core::MAX_NOTES {
            self.warn_once(
                "odt_too_many_notes",
                "Excess ODT note metadata was imported as visible text",
            );
            self.push_visible_note_fallback(&note);
            return;
        }
        if self.active_text.is_none() {
            self.warn_once(
                "odt_unanchored_note",
                "Note outside editable text was imported as visible text",
            );
            self.push_visible_note_fallback(&note);
            return;
        }
        let duplicate = match identity {
            NoteIdentity::Native(id) => self.notes.contains_key(id),
            NoteIdentity::Writer(id) => !self.writer_note_ids.insert(id.clone()),
        };
        if duplicate {
            self.warn_once(
                "odt_duplicate_note",
                "Duplicate note metadata was imported as visible text",
            );
            self.push_visible_note_fallback(&note);
            return;
        }
        let id = match identity {
            NoteIdentity::Native(id) => id.clone(),
            NoteIdentity::Writer(id) => self.writer_model_note_id(id),
        };
        self.notes.insert(
            id.clone(),
            Note {
                id: id.clone(),
                kind,
                body,
            },
        );
        if let Some(active) = self.active_text.as_mut() {
            active.push_note_reference(InlineNoteReference { id, kind, label });
        }
    }

    fn writer_model_note_id(&self, source_id: &str) -> String {
        let preferred = format!("note-writer-{source_id}");
        let reserved = |id: &str| {
            self.annotation_ids.reserved_note_ids.contains(id) || self.notes.contains_key(id)
        };
        if !reserved(&preferred) {
            return preferred;
        }
        let mut suffix = 2;
        loop {
            let candidate = format!("{preferred}-{suffix}");
            if !reserved(&candidate) {
                return candidate;
            }
            suffix += 1;
        }
    }

    fn push_visible_note_fallback(&mut self, note: &NoteParse) {
        let mut text = String::new();
        let kind = note.display_kind.unwrap_or(NoteKind::Footnote);
        text.push('[');
        text.push_str(note_kind_name(kind));
        let citation = note.citation.value.trim();
        if !citation.is_empty() {
            text.push(' ');
            text.push_str(citation);
        }
        let body = note.body.value.trim();
        if !body.is_empty() {
            text.push_str(": ");
            text.push_str(body);
        }
        text.push(']');
        if let Some(active) = self.active_text.as_mut() {
            active.text.push_str(&text);
        } else {
            self.push_block(Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: StyleId::from("body"),
                format: Default::default(),
                inlines: vec![Inline::text(text)],
            }));
        }
    }

    fn start_and_finish_empty_annotation(
        &mut self,
        start: &BytesStart<'_>,
        position: u64,
    ) -> Result<(), OdtError> {
        self.start_annotation(start, position)?;
        if self.active_annotation.is_some() {
            self.finish_annotation_anchor();
        }
        Ok(())
    }

    fn finish_annotation_anchor(&mut self) {
        let Some(annotation) = self.active_annotation.take() else {
            return;
        };
        self.annotation_depth = 0;
        let Some(name) = annotation.name else {
            self.warn_once(
                "odt_unanchored_comment",
                "Comments without a supported text range were omitted during import",
            );
            return;
        };
        if self.active_text.is_none() {
            self.warn_once(
                "odt_unanchored_comment",
                "Comment annotation outside editable text was ignored during import",
            );
            return;
        }
        if annotation.formatting_flattened {
            self.warn_once(
                "odt_comment_formatting_flattened",
                "Formatted comment content was imported as plain text",
            );
        }
        let now = Timestamp::now();
        let author = normalize_comment_author(Some(&annotation.author)).unwrap_or_else(|_| {
            normalize_comment_author(None).expect("default comment author should be valid")
        });
        let Some(body) = validate_comment_body(&annotation.body)
            .ok()
            .filter(|_| !annotation.body_overflowed)
        else {
            self.warn_once(
                "odt_invalid_comment",
                "Invalid comment body was ignored during import",
            );
            return;
        };
        let created_at = annotation
            .created_at
            .and_then(|value| value.parse::<Timestamp>().ok());
        let preferred_id = annotation
            .native_id
            .clone()
            .or_else(|| validate_comment_id(&name).ok());
        let id = preferred_id
            .filter(|id| {
                self.comments.get(id).is_none_or(|existing| {
                    annotation.native_id.is_some()
                        && existing.author == author
                        && existing.body == body
                        && existing.resolved == annotation.resolved
                        && created_at.is_none_or(|date| existing.created_at == date)
                })
            })
            .unwrap_or_else(|| self.next_imported_comment_id());
        let created_at = created_at.unwrap_or(now);
        self.comments.entry(id.clone()).or_insert(CommentThread {
            id: id.clone(),
            author,
            body,
            created_at,
            updated_at: created_at,
            resolved: annotation.resolved,
        });
        if let Some(active) = self.active_text.as_mut() {
            active.push_comment_id(id.clone());
        }
        self.annotation_ranges.push((name, id));
    }

    fn end_annotation_anchor(
        &mut self,
        start: &BytesStart<'_>,
        position: u64,
    ) -> Result<(), OdtError> {
        let Some(name) = attr_value(start, b"name")? else {
            return Ok(());
        };
        let Some(index) = self
            .annotation_ranges
            .iter()
            .rposition(|(active, _)| active == &name)
            .filter(|_| self.annotation_ids.range_markers.contains(&position))
        else {
            self.warn_once(
                "odt_unsupported_comment",
                "An unmatched comment range end was ignored during import",
            );
            return Ok(());
        };
        let (_, id) = self.annotation_ranges.remove(index);
        if !self
            .annotation_ranges
            .iter()
            .any(|(_, active_id)| active_id == &id)
        {
            if let Some(active) = self.active_text.as_mut() {
                active.pop_comment_id(&id);
            }
        }
        Ok(())
    }

    fn text(&mut self, value: &str) {
        if self.unsupported_depth > 0 {
            return;
        }
        if let Some(frame) = self.active_frame.as_mut() {
            if frame.depth == 1 {
                let destination = match frame.capture_alt {
                    Some(ImageAltElement::Description) => frame.description.as_mut(),
                    Some(ImageAltElement::Title) => frame.title.as_mut(),
                    None => None,
                };
                if let Some(destination) = destination {
                    destination.push_str(value);
                }
            }
            return;
        }
        if let Some(note) = self.active_note.as_mut() {
            note.text(value);
            return;
        }
        if let Some(annotation) = self.active_annotation.as_mut() {
            annotation.text(value);
            return;
        }
        if let Some(active) = self.active_text.as_mut() {
            active.text.push_str(value);
        }
    }

    fn start_page_field(&mut self, field: PageField) {
        self.push_page_field(field);
        self.unsupported_depth = 1;
    }

    fn push_page_field(&mut self, field: PageField) {
        if let Some(active) = self.active_text.as_mut() {
            active.push_field(field);
        }
    }

    fn start_writer_list_style(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        self.active_writer_list_style =
            attr_value_exact(start, b"style:name")?.map(|name| WriterListStyle {
                name,
                decimal_levels: 0,
                mixed_numbering: false,
            });
        Ok(())
    }

    fn record_writer_list_level(
        &mut self,
        start: &BytesStart<'_>,
        numbered: bool,
    ) -> Result<(), OdtError> {
        let Some(style) = self.active_writer_list_style.as_mut() else {
            return Ok(());
        };
        let Some(level) =
            attr_value_exact(start, b"text:level")?.and_then(|value| value.parse::<u8>().ok())
        else {
            style.mixed_numbering = true;
            return Ok(());
        };
        if level > MAX_LIST_LEVEL {
            return Ok(());
        }
        let Some(bit) = level.checked_sub(1).map(|shift| 1_u16 << shift) else {
            style.mixed_numbering = true;
            return Ok(());
        };
        // Writer adds its local marker format when resaving the generated decimal style.
        let expected = format!("%{level}%.");
        if numbered
            && style.decimal_levels & bit == 0
            && attr_value_exact(start, b"loext:num-list-format")?.as_deref() == Some(&expected)
            && attr_value_exact(start, b"style:num-format")?.as_deref() == Some("1")
            && attr_value_exact(start, b"style:num-suffix")?.as_deref() == Some(".")
            && matches!(
                attr_value_exact(start, b"style:num-prefix")?.as_deref(),
                None | Some("")
            )
            && matches!(
                attr_value_exact(start, b"text:start-value")?.as_deref(),
                None | Some("1")
            )
            && matches!(
                attr_value_exact(start, b"text:display-levels")?.as_deref(),
                None | Some("1")
            )
        {
            style.decimal_levels |= bit;
        } else {
            style.mixed_numbering = true;
        }
        Ok(())
    }

    fn finish_writer_list_style(&mut self) {
        if let Some(style) = self.active_writer_list_style.take() {
            let supported =
                !style.mixed_numbering && style.decimal_levels == (1_u16 << MAX_LIST_LEVEL) - 1;
            self.writer_list_styles
                .entry(style.name)
                .and_modify(|accepted| *accepted = false)
                .or_insert(supported);
        }
    }

    fn start_list(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        let style = attr_value(start, b"style-name")?;
        if style.is_none()
            && self.active_text.is_none()
            && attr_value_exact(start, b"word900:list-continuation")?.as_deref() == Some("true")
        {
            if let [.., ParseContext::List {
                definition_id,
                ordered,
                native_depth: Some(depth),
                ..
            }, ParseContext::ListItem { .. }] = self.contexts.as_slice()
            {
                if *depth < MAX_LIST_LEVEL {
                    self.contexts.push(ParseContext::List {
                        definition_id: definition_id.clone(),
                        ordered: *ordered,
                        native_depth: Some(depth + 1),
                        writer_decimal: None,
                        items: Vec::new(),
                    });
                    return Ok(());
                }
            }
        }

        let writer_parent = match self.contexts.as_slice() {
            [.., ParseContext::List {
                definition_id,
                writer_decimal: Some(parent),
                ..
            }, ParseContext::ListItem { .. }]
                if style.is_none() =>
            {
                Some((definition_id.clone(), parent.level.saturating_add(1)))
            }
            _ => None,
        };
        let writer_level = writer_parent.as_ref().map(|(_, level)| *level).or_else(|| {
            style
                .as_ref()
                .filter(|id| self.writer_list_styles.get(*id) == Some(&true))
                .map(|_| 1)
        });
        let writer_decimal = writer_level.map(|level| WriterDecimalList {
            level,
            simple: level <= MAX_LIST_LEVEL
                && if level == 1 {
                    start.attributes().all(|attribute| {
                        attribute.is_ok_and(|attribute| {
                            matches!(attribute.key.as_ref(), b"text:style-name" | b"xml:id")
                        })
                    })
                } else {
                    start.attributes().next().is_none()
                },
        });
        if writer_decimal.as_ref().is_some_and(|writer| !writer.simple)
            && (matches!(
                attr_value_exact(start, b"text:continue-numbering")?.as_deref(),
                Some("true" | "1")
            ) || attr_value_exact(start, b"text:continue-list")?.is_some())
        {
            self.warn_writer_list_numbering();
        }

        self.list_counter += 1;
        let ordered = writer_decimal.is_some()
            || style
                .as_deref()
                .map(|value| {
                    let lower = value.to_ascii_lowercase();
                    lower == ORDERED_LIST_STYLE || lower.ends_with("-ordered")
                })
                .unwrap_or(false);
        let native_depth = (matches!(
            style.as_deref(),
            Some(ORDERED_LIST_STYLE | UNORDERED_LIST_STYLE)
        ) && attr_value_exact(start, b"word900:flat-list")?.as_deref()
            == Some("true"))
        .then_some(1);
        let definition_id = style
            .or_else(|| writer_parent.map(|(definition_id, _)| definition_id))
            .unwrap_or_else(|| format!("list-{}", self.list_counter));
        self.lists.insert(
            definition_id.clone(),
            ListDefinition {
                ordered,
                marker: None,
            },
        );
        self.contexts.push(ParseContext::List {
            definition_id,
            ordered,
            native_depth,
            writer_decimal,
            items: Vec::new(),
        });
        Ok(())
    }

    fn start_list_item(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        let mut writer_numbering_override = false;
        let native_depth = match self.contexts.last_mut() {
            Some(ParseContext::List {
                native_depth,
                writer_decimal,
                ..
            }) => {
                if let Some(writer) = writer_decimal {
                    writer.simple &= start.attributes().next().is_none();
                    writer_numbering_override =
                        attr_value_exact(start, b"text:start-value")?.is_some();
                }
                *native_depth
            }
            _ => None,
        };
        if writer_numbering_override {
            self.warn_writer_list_numbering();
        }
        let native_level = if native_depth.is_some() {
            attr_value_exact(start, b"word900:list-level")?
                .and_then(|value| value.parse::<u8>().ok())
        } else {
            None
        };
        let legacy_level = attr_value(start, b"level")?.and_then(|value| value.parse::<u8>().ok());
        self.contexts.push(ParseContext::ListItem {
            level: native_level
                .or(legacy_level)
                .or(native_depth)
                .unwrap_or(1)
                .clamp(1, MAX_LIST_LEVEL),
            blocks: Vec::new(),
            continuation: None,
        });
        Ok(())
    }

    fn warn_writer_list_numbering(&mut self) {
        self.warn_once(
            "odt_unsupported_list_numbering",
            "Writer list restart or continuation numbering was omitted during import",
        );
    }

    fn start_frame(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
    ) -> Result<(), OdtError> {
        let alt_text = style_xml_attribute(start, resolver, SVG_NAMESPACE, b"title")?;
        let alignment = attr_value_exact(start, b"word900:alignment")?
            .as_deref()
            .and_then(parse_image_alignment);
        let scale_percent = attr_value_exact(start, b"word900:scale-percent")?
            .and_then(|value| value.parse::<u16>().ok())
            .map(|value| value.clamp(25, 200));
        let caption =
            attr_value_exact(start, b"word900:caption")?.filter(|value| !value.trim().is_empty());
        let graphic_style = style_xml_attribute(start, resolver, DRAW_NAMESPACE, b"style-name")?;
        let as_char = style_xml_attribute(start, resolver, IMAGE_TEXT_NAMESPACE, b"anchor-type")?
            .as_deref()
            == Some("as-char");
        let standard_geometry = as_char
            && resolver.resolve_element(start.name()).0 == ResolveResult::Bound(DRAW_NAMESPACE)
            && style_xml_attribute(start, resolver, DRAW_NAMESPACE, b"transform")?.is_none()
            && self
                .image_styles
                .allows_native_geometry(graphic_style.as_deref());
        let dimensions = if standard_geometry {
            let width = style_xml_attribute(start, resolver, SVG_NAMESPACE, b"width")?;
            let height = style_xml_attribute(start, resolver, SVG_NAMESPACE, b"height")?;
            width
                .as_deref()
                .and_then(image_styles::length_emu)
                .zip(height.as_deref().and_then(image_styles::length_emu))
        } else {
            None
        };
        self.active_frame = Some(ImageFrame {
            alt_text,
            description: None,
            title: None,
            href: None,
            alignment,
            scale_percent,
            caption,
            dimensions,
            capture_alt: None,
            depth: 0,
        });
        Ok(())
    }

    fn read_frame_child(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
        empty: bool,
    ) -> Result<(), OdtError> {
        let frame = self.active_frame.as_mut().expect("frame is open");
        let direct = frame.depth == 0;
        frame.depth += usize::from(!empty);
        let (namespace, local) = resolver.resolve_element(start.name());
        match (direct, namespace, local.as_ref()) {
            (true, ResolveResult::Bound(DRAW_NAMESPACE), b"image") if frame.href.is_none() => {
                frame.href = style_xml_attribute(start, resolver, XLINK_NAMESPACE, b"href")?;
            }
            (true, ResolveResult::Bound(SVG_NAMESPACE), b"desc") if frame.description.is_none() => {
                frame.description = Some(String::new());
                frame.capture_alt = (!empty).then_some(ImageAltElement::Description);
            }
            (true, ResolveResult::Bound(SVG_NAMESPACE), b"title") if frame.title.is_none() => {
                frame.title = Some(String::new());
                frame.capture_alt = (!empty).then_some(ImageAltElement::Title);
            }
            _ => {
                frame.dimensions = None;
                match frame.capture_alt.take() {
                    Some(ImageAltElement::Description) => frame.description = None,
                    Some(ImageAltElement::Title) => frame.title = None,
                    None => {}
                }
                self.warn_unsupported_element(local.as_ref());
            }
        }
        Ok(())
    }

    fn finish_text_block(&mut self) {
        let Some(mut active) = self.active_text.take() else {
            return;
        };
        active.flush();
        let TextPageBreaks {
            before,
            after,
            carrier,
        } = active.page_breaks;
        let previous_break_after = std::mem::take(&mut self.last_break_after);
        if before && !previous_break_after {
            self.push_block(Block::PageBreak);
        }
        let empty_carrier = before
            && carrier
            && active.inlines.is_empty()
            && active.embedded_blocks.is_empty()
            && matches!(
                &active.kind,
                ActiveTextKind::Paragraph {
                    bookmark_id: None,
                    ..
                }
            );
        if !empty_carrier {
            self.finish_text_block_contents(active);
        }
        if after {
            self.push_block(Block::PageBreak);
            self.last_break_after = true;
        }
    }

    fn finish_text_block_contents(&mut self, mut active: ActiveText) {
        let mut embedded = std::mem::take(&mut active.embedded_blocks);
        let block = match active.kind {
            ActiveTextKind::Paragraph {
                mut bookmark_id,
                style,
                format,
            } => {
                if let [picture] = embedded.as_mut_slice() {
                    if bookmark_id.is_none() && picture.inline_offset == 0 {
                        let label = active
                            .image_caption_follows_frame
                            .then(|| plain_image_caption(&active.inlines))
                            .flatten();
                        if let Some(label) = label {
                            let caption = &mut picture.image.presentation.caption;
                            if active.visible_image_caption && caption.as_deref() == Some(label) {
                                active.inlines.clear();
                            } else if active.named_image_caption
                                && picture.infer_alignment
                                && caption.is_none()
                                && label.len() <= MAX_WRITER_IMAGE_CAPTION_BYTES
                                && !label.trim().is_empty()
                            {
                                *caption = Some(label.to_owned());
                                active.inlines.clear();
                            }
                        }
                        if picture.infer_alignment
                            && (active.inlines.is_empty() || active.image_caption_follows_frame)
                        {
                            if let Some(alignment) = active.image_alignment {
                                picture.image.presentation.alignment = alignment;
                            }
                        }
                    }
                }
                if !embedded.is_empty() {
                    if !active.revision_boundaries.is_empty() {
                        self.warn_unsupported_revision();
                    }
                    // The model stores images as blocks. Split mixed paragraphs at
                    // the image so prose remains on the original side of it.
                    let mut inlines = active.inlines.into_iter();
                    let mut inline_offset = 0;
                    for picture in embedded {
                        let count = picture.inline_offset - inline_offset;
                        if count > 0 || bookmark_id.is_some() {
                            self.push_block(Block::Paragraph(Paragraph {
                                bookmark_id: bookmark_id.take(),
                                style: style.clone(),
                                format: format.clone(),
                                inlines: inlines.by_ref().take(count).collect(),
                            }));
                        }
                        inline_offset = picture.inline_offset;
                        self.push_block(Block::Image(picture.image));
                    }
                    let rest = inlines.collect::<Vec<_>>();
                    if !rest.is_empty() {
                        self.push_block(Block::Paragraph(Paragraph {
                            bookmark_id,
                            style,
                            format,
                            inlines: rest,
                        }));
                    }
                    return;
                }
                if bookmark_id.is_none()
                    && active.revision_boundaries.is_empty()
                    && is_image_paragraph_style(style.as_str())
                    && active.inlines.iter().all(|inline| {
                        inline.text.trim().is_empty()
                            && inline.field.is_none()
                            && inline.note_reference.is_none()
                            && inline.comment_ids.is_empty()
                            && inline.tracked_change.is_none()
                    })
                {
                    return;
                }
                active.revision_boundaries.append_to(&mut active.inlines);
                Block::Paragraph(Paragraph {
                    bookmark_id,
                    style,
                    format,
                    inlines: active.inlines,
                })
            }
            ActiveTextKind::Heading { bookmark_id, level } => Block::Heading(Heading {
                bookmark_id,
                level,
                inlines: active.inlines,
            }),
            ActiveTextKind::TableOfContents { title, entries } => {
                if visible_table_of_contents_matches_metadata(&title, &entries, &active.inlines) {
                    Block::TableOfContents(TableOfContents { title, entries })
                } else {
                    self.warn(
                        "odt_unsupported_toc_metadata",
                        "Unsupported 900Word table-of-contents metadata was imported as normal text",
                    );
                    Block::Paragraph(Paragraph {
                        bookmark_id: None,
                        style: StyleId::from(TOC_PARAGRAPH_STYLE),
                        format: Default::default(),
                        inlines: active.inlines,
                    })
                }
            }
        };
        self.push_block(block);
        for picture in embedded {
            self.push_block(Block::Image(picture.image));
        }
    }

    fn finish_list_item(&mut self) {
        let Some(ParseContext::ListItem {
            level,
            blocks,
            continuation,
        }) = self.contexts.pop()
        else {
            self.warn("odt_misnested_list_item", "Misnested list item was ignored");
            return;
        };
        match self.contexts.last_mut() {
            Some(ParseContext::List {
                items,
                writer_decimal,
                ..
            }) => {
                if let Some(writer) = writer_decimal {
                    writer.simple &= matches!(
                        blocks.as_slice(),
                        [Block::Paragraph(_) | Block::Heading(_)]
                            | [Block::Paragraph(_) | Block::Heading(_), Block::List(_)]
                    );
                }
                items.push(ListItem { level, blocks });
                if let Some(continuation) = continuation {
                    items.extend(continuation.items);
                }
            }
            _ => self.warn(
                "odt_misnested_list_item",
                "List item outside a list was ignored",
            ),
        }
    }

    fn finish_list(&mut self) {
        let Some(ParseContext::List {
            definition_id,
            ordered,
            native_depth,
            writer_decimal,
            items,
        }) = self.contexts.pop()
        else {
            self.warn("odt_misnested_list", "Misnested list was ignored");
            return;
        };
        self.lists.insert(
            definition_id.clone(),
            ListDefinition {
                ordered,
                marker: None,
            },
        );
        let mut list = ListBlock {
            definition_id,
            items,
        };
        if let [.., ParseContext::List {
            writer_decimal: Some(parent),
            ..
        }, ParseContext::ListItem { .. }] = self.contexts.as_mut_slice()
        {
            parent.simple &= writer_decimal
                .as_ref()
                .is_some_and(|child| child.simple && child.level > 1 && !list.items.is_empty());
        }
        if writer_decimal.is_some_and(|writer| writer.simple && writer.level == 1) {
            let items = std::mem::take(&mut list.items);
            flatten_writer_list_items(items, 1, &mut list.items);
        }
        if native_depth.is_some_and(|depth| depth > 1) {
            if let Some(ParseContext::ListItem {
                blocks,
                continuation,
                ..
            }) = self.contexts.last_mut()
            {
                if let Some(earlier) = continuation.replace(list) {
                    blocks.push(Block::List(earlier));
                }
                return;
            }
        }
        self.push_block(Block::List(list));
    }

    fn finish_table_cell(&mut self) {
        let Some(ParseContext::TableCell {
            presentation,
            blocks,
        }) = self.contexts.pop()
        else {
            self.warn(
                "odt_misnested_table_cell",
                "Misnested table cell was ignored",
            );
            return;
        };
        match self.contexts.last_mut() {
            Some(ParseContext::TableRow { cells }) => cells.push(TableCell {
                presentation,
                blocks,
            }),
            _ => self.warn(
                "odt_misnested_table_cell",
                "Table cell outside a table row was ignored",
            ),
        }
    }

    fn finish_table_row(&mut self) {
        let Some(ParseContext::TableRow { cells }) = self.contexts.pop() else {
            self.warn("odt_misnested_table_row", "Misnested table row was ignored");
            return;
        };
        match self.contexts.last_mut() {
            Some(ParseContext::Table { rows, .. }) => rows.push(TableRow { cells }),
            _ => self.warn(
                "odt_misnested_table_row",
                "Table row outside a table was ignored",
            ),
        }
    }

    fn finish_table(&mut self) {
        let Some(ParseContext::Table {
            column_widths,
            declarations,
            rows,
        }) = self.contexts.pop()
        else {
            self.warn("odt_misnested_table", "Misnested table was ignored");
            return;
        };
        let mut table = Table {
            column_widths,
            rows,
        };
        let columns = table.editable_column_count().unwrap_or(0);
        let legacy_widths = sanitize_table_column_widths(&table.column_widths, columns);
        if !table.column_widths.is_empty() && legacy_widths.is_none() {
            self.warn(
                "odt_invalid_table_column_widths",
                "Unsupported 900Word table column width metadata was ignored",
            );
        }
        let standard_widths = declarations.normalized_widths(columns);
        if declarations.has_styled_columns() && standard_widths.is_none() {
            self.warn_unsupported_table_columns();
        }
        // Standard declarations reflect changes made by external editors.
        table.column_widths = standard_widths
            .or_else(|| {
                if declarations.allows_legacy_metadata() {
                    legacy_widths
                } else {
                    None
                }
            })
            .unwrap_or_default();
        self.push_block(Block::Table(table));
    }

    fn finish_frame(&mut self) {
        let Some(frame) = self.active_frame.take() else {
            return;
        };

        let Some(href) = frame.href else {
            self.warn(
                "odt_image_missing_href",
                "Image frame without a package href was ignored",
            );
            return;
        };

        if href.contains(':') || href.starts_with('/') || href.contains("..") {
            self.warn(
                "odt_unsafe_image_href",
                "Unsafe image reference was ignored",
            );
            return;
        }

        let Some(payload) = self.asset_payloads.get(&href) else {
            self.warn(
                "odt_missing_image_payload",
                "Image payload was missing from the package",
            );
            return;
        };

        let asset_id = payload.id.clone();
        self.assets
            .entry(asset_id.clone())
            .or_insert_with(|| AssetRef {
                id: asset_id.clone(),
                media_type: payload.media_type.clone(),
                byte_len: payload.bytes.len(),
                bytes: payload.bytes.clone(),
                original_name: None,
            });

        let inferred_scale =
            frame
                .dimensions
                .zip(payload.dimensions)
                .and_then(|((width, height), pixels)| {
                    image_styles::scale_percent(width, height, pixels)
                });
        let infer_alignment = frame.alignment.is_none() && inferred_scale.is_some();
        let image = ImageBlock {
            asset_id,
            presentation: ImagePresentation {
                alignment: frame.alignment.unwrap_or_default(),
                scale_percent: frame.scale_percent.or(inferred_scale).unwrap_or(100),
                caption: frame.caption,
            },
            alt_text: frame.description.or(frame.title).or(frame.alt_text),
        };

        if let Some(active) = self.active_text.as_mut() {
            active.flush();
            active.embedded_blocks.push(EmbeddedImage {
                inline_offset: active.inlines.len(),
                image,
                infer_alignment,
            });
        } else {
            self.push_block(Block::Image(image));
        }
    }

    fn push_block(&mut self, block: Block) {
        self.last_break_after = false;
        match self.contexts.last_mut() {
            Some(ParseContext::ListItem {
                blocks,
                continuation,
                ..
            }) => {
                // Only a trailing generated sublist can be lifted without reordering text.
                if let Some(earlier) = continuation.take() {
                    blocks.push(Block::List(earlier));
                }
                blocks.push(block);
            }
            Some(ParseContext::TableCell { blocks, .. }) => blocks.push(block),
            Some(_) => self.warn(
                "odt_unsupported_structure",
                "Block appeared in an unsupported ODT container and was ignored",
            ),
            None => self.blocks.push(block),
        }
    }

    fn warn(&mut self, code: &str, message: &str) {
        self.warnings.push(DocumentWarning {
            code: code.to_string(),
            message: message.to_string(),
        });
    }

    fn warn_once(&mut self, code: &str, message: &str) {
        if !self.warnings.iter().any(|warning| warning.code == code) {
            self.warn(code, message);
        }
    }

    fn flatten_section(&mut self) {
        self.warn_once(
            "odt_section_flattened",
            "Supported section contents were imported without their section settings",
        );
    }

    fn omit_hidden_section(&mut self, start: &BytesStart<'_>) -> Result<bool, OdtError> {
        if local_name(start.name().as_ref()) != b"section" || section_is_visible(start)? {
            return Ok(false);
        }
        self.warn_once(
            "odt_hidden_section_omitted",
            "Hidden or conditional sections were omitted from the imported document",
        );
        Ok(true)
    }

    fn warn_unsupported_element(&mut self, name: &[u8]) {
        if let Some(active) = self.active_text.as_mut() {
            active.named_image_caption = false;
        }
        let local = String::from_utf8_lossy(name).into_owned();
        if self.unsupported_elements.insert(local.clone()) {
            self.warnings.push(DocumentWarning {
                code: "odt_unsupported_element".to_string(),
                message: format!("Unsupported ODT element '{local}' was ignored during import"),
            });
        }
    }

    fn can_read_native_toc(&self) -> bool {
        self.unsupported_depth == 0
            && self.active_text.is_none()
            && self.active_note.is_none()
            && self.active_annotation.is_none()
            && self.active_frame.is_none()
    }

    fn record_native_toc(&mut self, candidate: Option<toc::Candidate>) {
        if self.saw_native_toc || candidate.is_none() {
            self.native_toc = None;
            self.warn_unsupported_native_toc();
        } else {
            self.native_toc = candidate;
        }
        self.saw_native_toc = true;
    }

    fn warn_unsupported_native_toc(&mut self) {
        self.warn_once(
            "odt_unsupported_table_of_contents",
            "Unsupported or stale ODT table of contents was imported as visible text",
        );
    }

    fn into_document(mut self, content: &str) -> Result<Document, OdtError> {
        if let Some(candidate) = self.native_toc.take() {
            if !candidate.promote(&mut self.blocks, content)? {
                self.warn_unsupported_native_toc();
            }
        }
        if !self.revisions.markers.is_empty() {
            self.warn_unsupported_revision();
        }
        if revisions::drop_unpaired_boundaries(&mut self.blocks) {
            self.warn_unsupported_revision();
        }
        if matches!(self.blocks.as_slice(), [Block::Paragraph(first), Block::PageBreak, ..]
            if first.style.as_str() == BLANK_START_STYLE && first.inlines.is_empty()
                && first.bookmark_id.is_none() && first.format.is_default())
        {
            self.blocks.remove(0);
        }
        if !self.annotation_ranges.is_empty() {
            self.warn_once(
                "odt_unsupported_comment",
                "An imported comment range did not close",
            );
        }
        let mut document = Document::new_untitled();
        document.sections = vec![Section {
            blocks: std::mem::take(&mut self.blocks),
            page: std::mem::take(&mut self.page),
            ..Section::default()
        }];
        if document.validate_tracked_paragraph_boundaries().is_err() {
            revisions::discard_native_boundaries(&mut document.sections[0].blocks);
            self.warn_unsupported_revision();
        }
        document.styles = self.styles;
        document.assets = self.assets;
        document.comments = self.comments;
        document.notes = self.notes;
        document.lists = self.lists;
        document.track_changes = self.track_changes;
        document.warnings = self.warnings;
        prune_unanchored_imported_comments(&mut document);
        Ok(document)
    }
}

#[derive(Debug)]
struct WriterListStyle {
    name: String,
    decimal_levels: u16,
    mixed_numbering: bool,
}

#[derive(Debug)]
struct WriterDecimalList {
    level: u8,
    simple: bool,
}

fn flatten_writer_list_items(items: Vec<ListItem>, level: u8, flat: &mut Vec<ListItem>) {
    for mut item in items {
        item.level = level;
        let child = if matches!(item.blocks.last(), Some(Block::List(_))) {
            item.blocks.pop()
        } else {
            None
        };
        flat.push(item);
        if let Some(Block::List(child)) = child {
            flatten_writer_list_items(child.items, level + 1, flat);
        }
    }
}

#[derive(Debug)]
enum ParseContext {
    List {
        definition_id: String,
        ordered: bool,
        native_depth: Option<u8>,
        writer_decimal: Option<WriterDecimalList>,
        items: Vec<ListItem>,
    },
    ListItem {
        level: u8,
        blocks: Vec<Block>,
        continuation: Option<ListBlock>,
    },
    Table {
        column_widths: Vec<u16>,
        declarations: table_widths::ColumnDeclarations,
        rows: Vec<TableRow>,
    },
    TableRow {
        cells: Vec<TableCell>,
    },
    TableCell {
        presentation: TableCellPresentation,
        blocks: Vec<Block>,
    },
}

#[derive(Debug)]
struct ImageFrame {
    alt_text: Option<String>,
    description: Option<String>,
    title: Option<String>,
    href: Option<String>,
    alignment: Option<ImageAlignment>,
    scale_percent: Option<u16>,
    caption: Option<String>,
    dimensions: Option<(f64, f64)>,
    capture_alt: Option<ImageAltElement>,
    depth: usize,
}

#[derive(Debug)]
enum ImageAltElement {
    Description,
    Title,
}

#[derive(Debug)]
struct EmbeddedImage {
    inline_offset: usize,
    image: ImageBlock,
    infer_alignment: bool,
}

#[derive(Debug)]
struct AnnotationParse {
    name: Option<String>,
    native_id: Option<String>,
    author: String,
    body: String,
    created_at: Option<String>,
    resolved: bool,
    field: AnnotationField,
    started_paragraph: bool,
    formatting_flattened: bool,
    body_overflowed: bool,
}

impl AnnotationParse {
    fn new(name: Option<String>, native_id: Option<String>, resolved: bool) -> Self {
        Self {
            name,
            native_id,
            author: String::new(),
            body: String::new(),
            created_at: None,
            resolved,
            field: AnnotationField::None,
            started_paragraph: false,
            formatting_flattened: false,
            body_overflowed: false,
        }
    }

    fn start(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        match local_name(start.name().as_ref()) {
            b"creator" => self.field = AnnotationField::Author,
            b"date" => self.field = AnnotationField::Date,
            b"p" => {
                self.field = AnnotationField::Body;
                if self.started_paragraph {
                    self.text("\n");
                }
                self.started_paragraph = true;
                self.formatting_flattened |= attr_value(start, b"style-name")?.is_some();
            }
            b"s" => {
                let count = attr_value(start, b"c")?
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(1)
                    .min(word_core::MAX_COMMENT_BODY_CHARS + 1);
                self.text(&" ".repeat(count));
            }
            b"line-break" => self.text("\n"),
            b"tab" => self.text("\t"),
            b"span" => self.formatting_flattened |= attr_value(start, b"style-name")?.is_some(),
            _ => self.formatting_flattened = true,
        }
        Ok(())
    }

    fn empty(&mut self, start: &BytesStart<'_>) -> Result<(), OdtError> {
        self.start(start)?;
        self.end(local_name(start.name().as_ref()));
        Ok(())
    }

    fn end(&mut self, name: &[u8]) {
        if name == b"creator" || name == b"date" || name == b"p" {
            self.field = AnnotationField::None;
        }
    }

    fn text(&mut self, value: &str) {
        match self.field {
            AnnotationField::Author => self.author.push_str(value),
            AnnotationField::Date => {
                let current = self.created_at.get_or_insert_with(String::new);
                current.push_str(value);
            }
            AnnotationField::Body => {
                if self.body.len().saturating_add(value.len())
                    > 4 * word_core::MAX_COMMENT_BODY_CHARS
                {
                    self.body_overflowed = true;
                } else if !self.body_overflowed {
                    self.body.push_str(value);
                }
            }
            AnnotationField::None => {}
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum AnnotationField {
    None,
    Author,
    Date,
    Body,
}

const NOTE_TEXT_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:text:1.0");

fn is_odf_note_markup(
    start: &BytesStart<'_>,
    resolver: &quick_xml::name::NamespaceResolver,
) -> bool {
    resolver.resolve_element(start.name()).0 == ResolveResult::Bound(NOTE_TEXT_NAMESPACE)
}

fn odf_note_attribute(
    start: &BytesStart<'_>,
    resolver: &quick_xml::name::NamespaceResolver,
    name: &[u8],
) -> Result<Option<String>, OdtError> {
    let mut value = None;
    for attribute in start.attributes().with_checks(true) {
        let attribute = attribute.map_err(|err| xml_error("content.xml", err))?;
        let (namespace, local) = resolver.resolve_attribute(attribute.key);
        if namespace == ResolveResult::Bound(NOTE_TEXT_NAMESPACE) && local.as_ref() == name {
            if value.is_some() {
                return Err(xml_error("content.xml", "duplicate note attribute"));
            }
            value = Some(
                attribute
                    .decoded_and_normalized_value(XmlVersion::Implicit1_0, start.decoder())
                    .map_err(|err| xml_error("content.xml", err))?
                    .into_owned(),
            );
        }
    }
    Ok(value)
}

fn writer_note_id(id: &str) -> bool {
    // Writer numbers footnotes and endnotes in one sequence, independent of class.
    id.strip_prefix("ftn").is_some_and(|number| {
        !number.is_empty()
            && number.len() <= 10
            && !number.starts_with('0')
            && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

#[derive(Debug)]
enum NoteIdentity {
    Native(String),
    Writer(String),
}

#[derive(Debug)]
struct NoteParse {
    identity: Option<NoteIdentity>,
    kind: Option<NoteKind>,
    display_kind: Option<NoteKind>,
    citation: NoteText,
    body: NoteText,
    field: NoteField,
    seen_citation: bool,
    seen_body: bool,
    body_has_paragraph: bool,
    paragraph_start: Option<(usize, usize, bool)>,
    ignored_depth: Option<usize>,
    unsupported_content: bool,
    overflowed: bool,
}

impl NoteParse {
    fn new(
        identity: Option<NoteIdentity>,
        kind: Option<NoteKind>,
        display_kind: Option<NoteKind>,
    ) -> Self {
        Self {
            identity,
            kind,
            display_kind,
            citation: NoteText::new(word_core::MAX_NOTE_LABEL_CHARS),
            body: NoteText::new(word_core::MAX_NOTE_BODY_CHARS),
            field: NoteField::None,
            seen_citation: false,
            seen_body: false,
            body_has_paragraph: false,
            paragraph_start: None,
            ignored_depth: None,
            unsupported_content: false,
            overflowed: false,
        }
    }

    fn element(
        &mut self,
        start: &BytesStart<'_>,
        resolver: &quick_xml::name::NamespaceResolver,
        depth: usize,
        empty: bool,
    ) -> Result<(), OdtError> {
        let name = start.local_name();
        let is_text = is_odf_note_markup(start, resolver);
        if is_text && name.as_ref() == b"hidden-paragraph" && self.field == NoteField::Paragraph {
            // Writer's field can hide the entire paragraph, including preceding text.
            if let Some((length, remaining, had_paragraph)) = self.paragraph_start.take() {
                self.body.value.truncate(length);
                self.body.remaining = remaining;
                self.body_has_paragraph = had_paragraph;
            }
            self.unsupported_content = true;
            self.ignored_depth = Some(3);
            return Ok(());
        }
        if self.ignored_depth.is_some() {
            return Ok(());
        }
        if !is_text || !section_is_visible(start)? {
            self.ignore_element(depth, empty);
            return Ok(());
        }

        match (depth, self.field, name.as_ref()) {
            (2, NoteField::None, b"note-citation") if !self.seen_citation && !self.seen_body => {
                self.seen_citation = true;
                if !empty {
                    self.field = NoteField::Citation;
                }
            }
            (2, NoteField::None, b"note-body") if !self.seen_body => {
                self.seen_body = true;
                if !empty {
                    self.field = NoteField::Body;
                }
            }
            (3, NoteField::Body, b"p") => {
                self.paragraph_start = Some((
                    self.body.value.len(),
                    self.body.remaining,
                    self.body_has_paragraph,
                ));
                if self.body_has_paragraph {
                    self.overflowed |= self.body.push("\n");
                }
                self.body_has_paragraph = true;
                if !empty {
                    self.field = NoteField::Paragraph;
                }
            }
            (_, NoteField::Paragraph | NoteField::Citation, b"s") => {
                let count = odf_note_attribute(start, resolver, b"c")?.map_or(1, |value| {
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|count| *count > 0)
                        .unwrap_or(usize::MAX)
                });
                if let Some(text) = self.active_text() {
                    let overflowed = text.push_spaces(count);
                    self.overflowed |= overflowed;
                }
                self.ignored_depth = (!empty).then_some(depth);
            }
            (_, NoteField::Paragraph | NoteField::Citation, b"line-break" | b"tab") => {
                self.text(if name.as_ref() == b"tab" { "\t" } else { "\n" });
                self.ignored_depth = (!empty).then_some(depth);
            }
            (_, NoteField::Paragraph, b"soft-page-break") if empty => {}
            (_, NoteField::Paragraph | NoteField::Citation, b"span")
                if start.attributes().next().is_none() => {}
            _ => self.ignore_element(depth, empty),
        }
        Ok(())
    }

    fn ignore_element(&mut self, depth: usize, empty: bool) {
        self.unsupported_content = true;
        self.ignored_depth = (!empty).then_some(depth);
    }

    fn end(&mut self, depth: usize) {
        if let Some(ignored) = self.ignored_depth {
            if depth != ignored {
                return;
            }
            self.ignored_depth = None;
        }
        if depth == 2 {
            self.field = NoteField::None;
        } else if depth == 3 && self.field == NoteField::Paragraph {
            self.field = NoteField::Body;
            self.paragraph_start = None;
        }
    }

    fn active_text(&mut self) -> Option<&mut NoteText> {
        if self.ignored_depth.is_some() {
            return None;
        }
        match self.field {
            NoteField::Citation => Some(&mut self.citation),
            NoteField::Paragraph => Some(&mut self.body),
            NoteField::None | NoteField::Body => None,
        }
    }

    fn text(&mut self, value: &str) {
        if let Some(text) = self.active_text() {
            let overflowed = text.push(value);
            self.overflowed |= overflowed;
        } else if self.ignored_depth.is_none() && !value.trim().is_empty() {
            self.unsupported_content = true;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoteField {
    None,
    Citation,
    Body,
    Paragraph,
}

#[derive(Debug)]
struct NoteText {
    value: String,
    remaining: usize,
}

impl NoteText {
    fn new(remaining: usize) -> Self {
        Self {
            value: String::new(),
            remaining,
        }
    }

    fn push(&mut self, value: &str) -> bool {
        for ch in value.chars() {
            if self.remaining == 0 {
                return true;
            }
            self.value.push(ch);
            self.remaining -= 1;
        }
        false
    }

    fn push_spaces(&mut self, count: usize) -> bool {
        let spaces = self.remaining.min(count);
        self.value.extend(std::iter::repeat_n(' ', spaces));
        self.remaining -= spaces;
        spaces < count
    }
}

#[derive(Debug)]
enum ActiveTextKind {
    Paragraph {
        bookmark_id: Option<String>,
        style: StyleId,
        format: ParagraphFormat,
    },
    Heading {
        bookmark_id: Option<String>,
        level: u8,
    },
    TableOfContents {
        title: String,
        entries: Vec<TableOfContentsEntry>,
    },
}

#[derive(Debug)]
struct ActiveText {
    kind: ActiveTextKind,
    page_breaks: TextPageBreaks,
    text: String,
    inlines: Vec<Inline>,
    mark_stack: Vec<Vec<InlineMark>>,
    style_stack: Vec<InlineStyle>,
    link_stack: Vec<Option<String>>,
    comment_stack: Vec<String>,
    tracked_change_stack: Vec<Option<TrackedChange>>,
    standard_tracked_change: Option<TrackedChange>,
    revision_boundaries: revisions::ParagraphBoundaries,
    embedded_blocks: Vec<EmbeddedImage>,
    visible_image_caption: bool,
    named_image_caption: bool,
    image_caption_follows_frame: bool,
    image_alignment: Option<ImageAlignment>,
}

impl ActiveText {
    fn paragraph(style: StyleId, format: ParagraphFormat, bookmark_id: Option<String>) -> Self {
        Self {
            kind: ActiveTextKind::Paragraph {
                bookmark_id,
                style,
                format,
            },
            text: String::new(),
            inlines: Vec::new(),
            mark_stack: Vec::new(),
            style_stack: Vec::new(),
            link_stack: Vec::new(),
            comment_stack: Vec::new(),
            tracked_change_stack: Vec::new(),
            standard_tracked_change: None,
            revision_boundaries: revisions::ParagraphBoundaries::default(),
            embedded_blocks: Vec::new(),
            visible_image_caption: false,
            named_image_caption: false,
            image_caption_follows_frame: false,
            image_alignment: None,
            page_breaks: TextPageBreaks::default(),
        }
    }

    fn heading(level: u8, bookmark_id: Option<String>) -> Self {
        Self {
            kind: ActiveTextKind::Heading { bookmark_id, level },
            text: String::new(),
            inlines: Vec::new(),
            mark_stack: Vec::new(),
            style_stack: Vec::new(),
            link_stack: Vec::new(),
            comment_stack: Vec::new(),
            tracked_change_stack: Vec::new(),
            standard_tracked_change: None,
            revision_boundaries: revisions::ParagraphBoundaries::default(),
            embedded_blocks: Vec::new(),
            visible_image_caption: false,
            named_image_caption: false,
            image_caption_follows_frame: false,
            image_alignment: None,
            page_breaks: TextPageBreaks::default(),
        }
    }

    fn table_of_contents(title: String, entries: Vec<TableOfContentsEntry>) -> Self {
        Self {
            kind: ActiveTextKind::TableOfContents { title, entries },
            text: String::new(),
            inlines: Vec::new(),
            mark_stack: Vec::new(),
            style_stack: Vec::new(),
            link_stack: Vec::new(),
            comment_stack: Vec::new(),
            tracked_change_stack: Vec::new(),
            standard_tracked_change: None,
            revision_boundaries: revisions::ParagraphBoundaries::default(),
            embedded_blocks: Vec::new(),
            visible_image_caption: false,
            named_image_caption: false,
            image_caption_follows_frame: false,
            image_alignment: None,
            page_breaks: TextPageBreaks::default(),
        }
    }

    fn set_bookmark_id(&mut self, bookmark_id: String) {
        match &mut self.kind {
            ActiveTextKind::Paragraph {
                bookmark_id: slot, ..
            }
            | ActiveTextKind::Heading {
                bookmark_id: slot, ..
            } => {
                if slot.is_none() {
                    *slot = Some(bookmark_id);
                }
            }
            ActiveTextKind::TableOfContents { .. } => {}
        }
    }

    fn flush(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.text);
        self.inlines.push(Inline {
            text,
            marks: self.active_marks(),
            link: self.active_link(),
            comment_ids: self.active_comment_ids(),
            style: self.active_style(),
            field: None,
            note_reference: None,
            tracked_change: self.active_tracked_change(),
        });
    }

    fn push_field(&mut self, field: PageField) {
        self.flush();
        self.inlines.push(Inline {
            text: field.fallback_text().to_string(),
            marks: self.active_marks(),
            link: self.active_link(),
            comment_ids: self.active_comment_ids(),
            style: self.active_style(),
            field: Some(field),
            note_reference: None,
            tracked_change: self.active_tracked_change(),
        });
    }

    fn push_note_reference(&mut self, reference: InlineNoteReference) {
        self.flush();
        self.inlines.push(Inline {
            text: reference.label.clone(),
            marks: self.active_marks(),
            link: self.active_link(),
            comment_ids: self.active_comment_ids(),
            style: self.active_style(),
            field: None,
            note_reference: Some(reference),
            tracked_change: self.active_tracked_change(),
        });
    }

    fn push_comment_id(&mut self, comment_id: String) {
        self.flush();
        if !self.comment_stack.contains(&comment_id) {
            self.comment_stack.push(comment_id);
        }
    }

    fn pop_comment_id(&mut self, comment_id: &str) {
        self.flush();
        if let Some(index) = self
            .comment_stack
            .iter()
            .rposition(|active| active == comment_id)
        {
            self.comment_stack.remove(index);
        }
    }

    fn active_marks(&self) -> Vec<InlineMark> {
        let mut active = BTreeSet::new();
        for marks in &self.mark_stack {
            for mark in marks {
                active.insert(mark_order(*mark));
            }
        }
        active.into_iter().map(mark_from_order).collect()
    }

    fn active_link(&self) -> Option<String> {
        self.link_stack.iter().rev().find_map(|href| href.clone())
    }

    fn active_comment_ids(&self) -> Vec<String> {
        self.comment_stack.clone()
    }

    fn active_tracked_change(&self) -> Option<TrackedChange> {
        self.standard_tracked_change.clone().or_else(|| {
            self.tracked_change_stack
                .iter()
                .rev()
                .find_map(|change| change.clone())
        })
    }

    fn active_style(&self) -> InlineStyle {
        let mut style = InlineStyle::default();
        for candidate in &self.style_stack {
            if candidate.font_family.is_some() {
                style.font_family = candidate.font_family.clone();
            }
            if candidate.font_size_pt.is_some() {
                style.font_size_pt = candidate.font_size_pt;
            }
            if candidate.text_color.is_some() {
                style.text_color = candidate.text_color.clone();
            }
            if candidate.highlight_color.is_some() {
                style.highlight_color = candidate.highlight_color.clone();
            }
        }
        style
    }
}

fn extract_odt_metadata(meta: &str) -> Result<(Option<String>, bool), OdtError> {
    let mut reader = Reader::from_str(meta);
    reader.config_mut().trim_text(false);
    let mut current = None::<&mut String>;
    let mut title = String::new();
    let mut generator = String::new();
    let mut saw_title = false;

    loop {
        match reader
            .read_event()
            .map_err(|err| xml_error("meta.xml", err))?
        {
            Event::Start(start) if !saw_title && local_name(start.name().as_ref()) == b"title" => {
                saw_title = true;
                current = Some(&mut title);
            }
            Event::Start(start) if start.name().as_ref() == b"meta:generator" => {
                current = Some(&mut generator);
            }
            Event::End(end)
                if local_name(end.name().as_ref()) == b"title"
                    || end.name().as_ref() == b"meta:generator" =>
            {
                current = None;
            }
            Event::Text(text) => {
                if let Some(value) = current.as_deref_mut() {
                    value.push_str(
                        &text
                            .xml10_content()
                            .map_err(|err| xml_error("meta.xml", err))?,
                    );
                }
            }
            Event::GeneralRef(reference) => {
                if let Some(value) = current.as_deref_mut() {
                    if let Some(text) = decode_general_ref(
                        &reference
                            .xml10_content()
                            .map_err(|err| xml_error("meta.xml", err))?,
                    ) {
                        value.push_str(&text);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok((
        (!title.is_empty()).then_some(title),
        generator.trim() == "900Word",
    ))
}

fn attr_value(start: &BytesStart<'_>, local: &[u8]) -> Result<Option<String>, OdtError> {
    for attr in start.attributes().with_checks(true) {
        let attr = attr.map_err(|err| xml_error("content.xml", err))?;
        if local_name(attr.key.as_ref()) == local {
            return Ok(Some(
                attr.decoded_and_normalized_value(XmlVersion::Implicit1_0, start.decoder())
                    .map_err(|err| xml_error("content.xml", err))?
                    .into_owned(),
            ));
        }
    }
    Ok(None)
}

fn attr_value_exact(start: &BytesStart<'_>, name: &[u8]) -> Result<Option<String>, OdtError> {
    for attr in start.attributes().with_checks(true) {
        let attr = attr.map_err(|err| xml_error("content.xml", err))?;
        if attr.key.as_ref() == name {
            return Ok(Some(
                attr.decoded_and_normalized_value(XmlVersion::Implicit1_0, start.decoder())
                    .map_err(|err| xml_error("content.xml", err))?
                    .into_owned(),
            ));
        }
    }
    Ok(None)
}

fn parse_table_cell_presentation(
    start: &BytesStart<'_>,
) -> Result<TableCellPresentation, OdtError> {
    let background_color = attr_value_exact(start, b"word900:cell-background-color")?
        .as_deref()
        .and_then(sanitize_table_cell_background_color);
    let text_alignment = attr_value_exact(start, b"word900:cell-text-align")?
        .as_deref()
        .and_then(parse_table_cell_alignment);
    let border = attr_value_exact(start, b"word900:cell-border")?
        .as_deref()
        .and_then(parse_table_cell_border)
        .unwrap_or_default();
    Ok(TableCellPresentation {
        background_color,
        text_alignment,
        border,
    })
}

fn unsupported_table_structure(name: &[u8]) -> bool {
    matches!(
        name,
        b"covered-table-cell"
            | b"table-columns"
            | b"table-header-columns"
            | b"table-column-group"
            | b"table-rows"
            | b"table-header-rows"
            | b"table-row-group"
    )
}

fn single_table_count(start: &BytesStart<'_>, name: &[u8]) -> Result<bool, OdtError> {
    Ok(attr_value(start, name)?.is_none_or(|value| value.trim().parse::<usize>() == Ok(1)))
}

fn parse_table_column_widths_metadata(value: &str) -> Option<Vec<u16>> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    let mut widths = Vec::new();
    for part in trimmed.split(',') {
        if part.is_empty()
            || !part.chars().all(|ch| ch.is_ascii_digit())
            || widths.len() >= MAX_TABLE_WIDTH_COLUMNS
        {
            return None;
        }
        widths.push(part.parse::<u16>().ok()?);
    }
    Some(widths)
}

fn parse_table_cell_alignment(value: &str) -> Option<ParagraphAlignment> {
    match value {
        "left" => Some(ParagraphAlignment::Left),
        "center" => Some(ParagraphAlignment::Center),
        "right" => Some(ParagraphAlignment::Right),
        "justify" => Some(ParagraphAlignment::Justify),
        _ => None,
    }
}

fn parse_table_cell_border(value: &str) -> Option<TableCellBorder> {
    match value {
        "visible" => Some(TableCellBorder::Visible),
        "hidden" => Some(TableCellBorder::Hidden),
        _ => None,
    }
}

fn parse_mm_attr(value: &str) -> Option<u16> {
    let trimmed = value.trim();
    let number = trimmed.strip_suffix("mm")?.trim();
    let parsed = number.parse::<u16>().ok()?;
    Some(parsed)
}

fn parse_paragraph_mm_attr(value: &str) -> Option<u16> {
    // Keep integer millimetres as written. Writer also emits rounded physical lengths.
    parse_mm_attr(value).or_else(|| page_layout::millimetres(value))
}

fn parse_signed_mm_attr(value: &str) -> Option<i16> {
    let trimmed = value.trim();
    let number = trimmed.strip_suffix("mm")?.trim();
    number.parse::<i16>().ok()
}

fn parse_line_height_per_mille(value: &str) -> Option<u16> {
    let trimmed = value.trim();
    let percent = trimmed.strip_suffix('%')?.trim();
    let parsed = percent.parse::<u16>().ok()?;
    Some(parsed.saturating_mul(10))
}

fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|byte| *byte == b':').next().unwrap_or(name)
}

fn paragraph_style_name(base_style: &str, format: &ParagraphFormat) -> String {
    let mut tokens = vec![format!("base-{}", encode_style_token(base_style))];
    if let Some(alignment) = format.alignment {
        tokens.push(format!(
            "a-{}",
            match alignment {
                ParagraphAlignment::Left => "left",
                ParagraphAlignment::Center => "center",
                ParagraphAlignment::Right => "right",
                ParagraphAlignment::Justify => "justify",
            }
        ));
    }
    if let Some(value) = format.line_spacing_per_mille {
        tokens.push(format!("ls-{value}"));
    }
    if let Some(value) = format.spacing_before_mm {
        tokens.push(format!("sb-{value}"));
    }
    if let Some(value) = format.spacing_after_mm {
        tokens.push(format!("sa-{value}"));
    }
    if let Some(value) = format.indent_start_mm {
        tokens.push(format!("is-{value}"));
    }
    if let Some(value) = format.indent_end_mm {
        tokens.push(format!("ie-{value}"));
    }
    if let Some(value) = format.first_line_indent_mm {
        tokens.push(format!("fi-{}", encode_signed_number(value)));
    }
    format!("{PARAGRAPH_STYLE_PREFIX}-{}", tokens.join("-"))
}

fn paragraph_style_from_name(style_name: &str) -> (String, ParagraphFormat) {
    let Some(tokens) = style_name.strip_prefix(&format!("{PARAGRAPH_STYLE_PREFIX}-")) else {
        return (style_name.to_string(), ParagraphFormat::default());
    };

    let mut base_style = "body".to_string();
    let mut format = ParagraphFormat::default();
    let parts: Vec<&str> = tokens.split('-').collect();
    let mut index = 0;
    while index + 1 < parts.len() {
        match parts[index] {
            "base" => base_style = decode_style_token(parts[index + 1]),
            "a" => {
                format.alignment = match parts[index + 1] {
                    "left" => Some(ParagraphAlignment::Left),
                    "center" => Some(ParagraphAlignment::Center),
                    "right" => Some(ParagraphAlignment::Right),
                    "justify" => Some(ParagraphAlignment::Justify),
                    _ => None,
                };
            }
            "ls" => format.line_spacing_per_mille = parts[index + 1].parse().ok(),
            "sb" => format.spacing_before_mm = parts[index + 1].parse().ok(),
            "sa" => format.spacing_after_mm = parts[index + 1].parse().ok(),
            "is" => format.indent_start_mm = parts[index + 1].parse().ok(),
            "ie" => format.indent_end_mm = parts[index + 1].parse().ok(),
            "fi" => format.first_line_indent_mm = decode_signed_number(parts[index + 1]),
            _ => {}
        }
        index += 2;
    }
    (base_style, format)
}

fn text_style_name(marks: &[InlineMark], inline_style: &InlineStyle) -> Option<String> {
    if marks.is_empty() && inline_style.is_default() {
        return None;
    }
    let orders: BTreeSet<u8> = marks.iter().copied().map(mark_order).collect();
    let mut tokens = Vec::new();
    for order in orders.iter() {
        tokens.push(
            match mark_from_order(*order) {
                InlineMark::Bold => "b",
                InlineMark::Italic => "i",
                InlineMark::Underline => "u",
                InlineMark::Strikethrough => "strike",
                InlineMark::Superscript => "super",
                InlineMark::Subscript => "sub",
            }
            .to_string(),
        );
    }
    if let Some(value) = inline_style.font_family.as_deref() {
        tokens.push(format!("ff-{}", encode_style_token(value)));
    }
    if let Some(value) = inline_style.font_size_pt {
        tokens.push(format!("fs-{value}"));
    }
    if let Some(value) = inline_style.text_color.as_deref().and_then(color_token) {
        tokens.push(format!("tc-{value}"));
    }
    if let Some(value) = inline_style
        .highlight_color
        .as_deref()
        .and_then(color_token)
    {
        tokens.push(format!("hc-{value}"));
    }
    Some(format!("{TEXT_STYLE_PREFIX}-{}", tokens.join("-")))
}

fn marks_from_text_style(style_name: &str) -> Vec<InlineMark> {
    let Some(tokens) = style_name.strip_prefix(&format!("{TEXT_STYLE_PREFIX}-")) else {
        return Vec::new();
    };

    let mut marks = BTreeSet::new();
    for token in tokens.split('-') {
        let mark = match token {
            "b" => Some(InlineMark::Bold),
            "i" => Some(InlineMark::Italic),
            "u" => Some(InlineMark::Underline),
            "strike" => Some(InlineMark::Strikethrough),
            "super" => Some(InlineMark::Superscript),
            "sub" => Some(InlineMark::Subscript),
            _ => None,
        };
        if let Some(mark) = mark {
            marks.insert(mark_order(mark));
        }
    }
    marks.into_iter().map(mark_from_order).collect()
}

fn is_supported_generated_text_style(style_name: &str) -> bool {
    let Some(tokens) = style_name.strip_prefix(&format!("{TEXT_STYLE_PREFIX}-")) else {
        return false;
    };
    if tokens.is_empty() {
        return false;
    }

    let parts: Vec<&str> = tokens.split('-').collect();
    let mut index = 0;
    while index < parts.len() {
        match parts[index] {
            "b" | "i" | "u" | "strike" | "super" | "sub" => index += 1,
            "ff" => {
                if index + 1 >= parts.len() || parts[index + 1].is_empty() {
                    return false;
                }
                index += 2;
            }
            "fs" => {
                if index + 1 >= parts.len() || parts[index + 1].parse::<u16>().is_err() {
                    return false;
                }
                index += 2;
            }
            "tc" | "hc" => {
                if index + 1 >= parts.len() {
                    return false;
                }
                let color = parts[index + 1];
                if color.len() != 6 || !color.chars().all(|ch| ch.is_ascii_hexdigit()) {
                    return false;
                }
                index += 2;
            }
            _ => return false,
        }
    }
    true
}

fn inline_style_from_text_style(style_name: &str) -> InlineStyle {
    let Some(tokens) = style_name.strip_prefix(&format!("{TEXT_STYLE_PREFIX}-")) else {
        return InlineStyle::default();
    };

    let mut style = InlineStyle::default();
    let parts: Vec<&str> = tokens.split('-').collect();
    let mut index = 0;
    while index + 1 < parts.len() {
        match parts[index] {
            "ff" => style.font_family = Some(decode_style_token(parts[index + 1])),
            "fs" => style.font_size_pt = parts[index + 1].parse().ok(),
            "tc" => style.text_color = Some(format!("#{}", parts[index + 1])),
            "hc" => style.highlight_color = Some(format!("#{}", parts[index + 1])),
            _ => {}
        }
        index += 1;
    }
    style
}

fn encode_style_token(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

fn decode_style_token(value: &str) -> String {
    value.replace('_', "-")
}

fn color_token(value: &str) -> Option<String> {
    let stripped = value.strip_prefix('#')?;
    if stripped.len() == 6 && stripped.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Some(stripped.to_ascii_lowercase())
    } else {
        None
    }
}

fn encode_signed_number(value: i16) -> String {
    if value < 0 {
        format!("n{}", value.abs())
    } else {
        value.to_string()
    }
}

fn decode_signed_number(value: &str) -> Option<i16> {
    if let Some(rest) = value.strip_prefix('n') {
        rest.parse::<i16>().ok().map(|number| -number)
    } else {
        value.parse::<i16>().ok()
    }
}

fn mark_order(mark: InlineMark) -> u8 {
    match mark {
        InlineMark::Bold => 0,
        InlineMark::Italic => 1,
        InlineMark::Underline => 2,
        InlineMark::Strikethrough => 3,
        InlineMark::Superscript => 4,
        InlineMark::Subscript => 5,
    }
}

fn mark_from_order(order: u8) -> InlineMark {
    match order {
        0 => InlineMark::Bold,
        1 => InlineMark::Italic,
        2 => InlineMark::Underline,
        3 => InlineMark::Strikethrough,
        4 => InlineMark::Superscript,
        _ => InlineMark::Subscript,
    }
}

fn sanitize_text_href(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(fragment) = trimmed.strip_prefix('#') {
        return sanitize_bookmark_id(fragment).map(|id| format!("#{id}"));
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn sanitize_toc_title(value: &str) -> String {
    let title = value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(word_core::MAX_TABLE_OF_CONTENTS_TITLE_CHARS)
        .collect::<String>();
    let trimmed = title.trim();
    if trimmed.is_empty() {
        "Contents".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_toc_entries_metadata(value: &str) -> Option<Vec<TableOfContentsEntry>> {
    if value.len() > MAX_TOC_ENTRIES_JSON_BYTES {
        return None;
    }
    let json_whitespace = [' ', '\t', '\n', '\r'];
    let mut remaining = value.trim_matches(json_whitespace).strip_prefix('[')?;
    let mut entries = Vec::new();
    if remaining.trim_start_matches(json_whitespace) == "]" {
        return Some(entries);
    }

    for _ in 0..word_core::MAX_TABLE_OF_CONTENTS_ENTRIES {
        let mut stream = serde_json::Deserializer::from_str(remaining).into_iter();
        let mut entry: TableOfContentsEntry = stream.next()?.ok()?;
        if !(1..=3).contains(&entry.level)
            || entry.text.is_empty()
            || entry.text.trim() != entry.text
            || entry.text.chars().count() > word_core::MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS
            || entry.text.chars().any(|ch| ch.is_control())
        {
            return None;
        }
        entry.target_bookmark_id = sanitize_bookmark_id(&entry.target_bookmark_id)?;
        entries.push(entry);

        let tail = remaining[stream.byte_offset()..].trim_start_matches(json_whitespace);
        if tail == "]" {
            return Some(entries);
        }
        remaining = tail.strip_prefix(',')?;
    }
    None
}

fn visible_table_of_contents_matches_metadata(
    title: &str,
    entries: &[TableOfContentsEntry],
    inlines: &[Inline],
) -> bool {
    let mut visible = inlines
        .iter()
        .flat_map(|inline| inline.text.chars().map(|ch| (ch, inline.link.as_deref())));
    if !title
        .trim()
        .chars()
        .all(|ch| visible.next() == Some((ch, None)))
    {
        return false;
    }

    for entry in entries {
        let prefix = ["\n", "\n  ", "\n    "][usize::from(entry.level.clamp(1, 3) - 1)];
        if !prefix.chars().all(|ch| visible.next() == Some((ch, None))) {
            return false;
        }
        if !entry.text.chars().all(|ch| {
            visible.next().is_some_and(|(visible_ch, link)| {
                ch == visible_ch
                    && link.and_then(|href| href.strip_prefix('#'))
                        == Some(entry.target_bookmark_id.as_str())
            })
        }) {
            return false;
        }
    }

    visible.next().is_none()
}

fn sanitize_bookmark_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if trimmed.len() > MAX_BOOKMARK_ID_BYTES {
        return None;
    }
    if chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn plain_image_caption(inlines: &[Inline]) -> Option<&str> {
    let [inline] = inlines else { return None };
    if !inline.marks.is_empty()
        || inline.link.is_some()
        || !inline.comment_ids.is_empty()
        || !inline.style.is_default()
        || inline.field.is_some()
        || inline.note_reference.is_some()
        || inline.tracked_change.is_some()
    {
        return None;
    }
    inline.text.strip_prefix('\n')
}

fn parse_image_alignment(value: &str) -> Option<ImageAlignment> {
    match value {
        "inline" => Some(ImageAlignment::Inline),
        "left" => Some(ImageAlignment::Left),
        "center" => Some(ImageAlignment::Center),
        "right" => Some(ImageAlignment::Right),
        _ => None,
    }
}

fn detect_image_media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn validate_image_payload(bytes: &[u8]) -> Option<&'static str> {
    validated_image_type_and_size(bytes).map(|(media_type, _)| media_type)
}

fn validated_image_type_and_size(bytes: &[u8]) -> Option<(&'static str, Option<(u32, u32)>)> {
    let media_type = detect_image_media_type(bytes)?;
    let dimensions = match image_pixel_dimensions(bytes) {
        ImageDimensions::Known(width, height) => {
            if width > MAX_IMAGE_DIMENSION
                || height > MAX_IMAGE_DIMENSION
                || width as u64 * height as u64 > MAX_IMAGE_PIXELS
            {
                return None;
            }
            Some((width, height))
        }
        ImageDimensions::Unknown => None,
        ImageDimensions::Malformed => return None,
    };
    Some((media_type, dimensions))
}

enum ImageDimensions {
    Known(u32, u32),
    Unknown,
    Malformed,
}

fn image_pixel_dimensions(bytes: &[u8]) -> ImageDimensions {
    if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
        return png_pixel_dimensions(bytes).map_or(ImageDimensions::Unknown, |(width, height)| {
            ImageDimensions::Known(width, height)
        });
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return jpeg_dimensions(bytes).map_or(ImageDimensions::Malformed, |(width, height)| {
            ImageDimensions::Known(width, height)
        });
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return gif_pixel_dimensions(bytes).map_or(ImageDimensions::Unknown, |(width, height)| {
            ImageDimensions::Known(width, height)
        });
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return webp_pixel_dimensions(bytes)
            .map_or(ImageDimensions::Malformed, |(width, height)| {
                ImageDimensions::Known(width, height)
            });
    }
    ImageDimensions::Unknown
}

fn png_pixel_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn gif_pixel_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 {
        return None;
    }
    let width = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
    let height = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
    Some((width, height))
}

fn webp_pixel_dimensions(bytes: &[u8]) -> Result<(u32, u32), ()> {
    if bytes.len() < 12 || !bytes.starts_with(b"RIFF") || &bytes[8..12] != b"WEBP" {
        return Err(());
    }
    let mut index = 12;
    let mut fallback = Err(());
    while index + 8 <= bytes.len() {
        let tag = &bytes[index..index + 4];
        let size = u32::from_le_bytes([
            bytes[index + 4],
            bytes[index + 5],
            bytes[index + 6],
            bytes[index + 7],
        ]) as usize;
        index += 8;
        let Some(end) = index.checked_add(size) else {
            return Err(());
        };
        if end > bytes.len() {
            return Err(());
        }
        let payload = &bytes[index..end];
        match tag {
            b"VP8X" => return webp_vp8x_canvas(payload),
            b"VP8 " if fallback.is_err() => fallback = webp_vp8_keyframe(payload),
            b"VP8L" if fallback.is_err() => fallback = webp_vp8l_header(payload),
            _ => {}
        }
        index = end + (size & 1);
    }
    fallback
}

fn webp_vp8x_canvas(payload: &[u8]) -> Result<(u32, u32), ()> {
    if payload.len() < 10 {
        return Err(());
    }
    let width =
        u32::from(payload[4]) | (u32::from(payload[5]) << 8) | (u32::from(payload[6]) << 16);
    let height =
        u32::from(payload[7]) | (u32::from(payload[8]) << 8) | (u32::from(payload[9]) << 16);
    Ok((width + 1, height + 1))
}

fn webp_vp8_keyframe(payload: &[u8]) -> Result<(u32, u32), ()> {
    if payload.len() < 10 || payload[3..6] != [0x9d, 0x01, 0x2a] {
        return Err(());
    }
    let width = u16::from_le_bytes([payload[6], payload[7]]) & 0x3fff;
    let height = u16::from_le_bytes([payload[8], payload[9]]) & 0x3fff;
    Ok((u32::from(width), u32::from(height)))
}

fn webp_vp8l_header(payload: &[u8]) -> Result<(u32, u32), ()> {
    if payload.len() < 5 || payload[0] != 0x2f {
        return Err(());
    }
    let bits = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
    let width = (bits & 0x3fff) + 1;
    let height = ((bits >> 14) & 0x3fff) + 1;
    Ok((width, height))
}

fn generic_imported_image_id(index: usize, media_type: &str) -> String {
    let extension = match media_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "bin",
    };
    format!("image-{index}.{extension}")
}

fn escape_xml(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            ch if is_legal_xml_char(ch) => output.push(ch),
            _ => {}
        }
    }
    output
}

fn escape_xml_attribute(input: &str) -> String {
    // XML parsers normalize literal attribute whitespace to spaces.
    escape_xml(input)
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
}

fn decode_general_ref(content: &str) -> Option<String> {
    if let Some(code) = numeric_char_ref_code(content) {
        return char::from_u32(code)
            .filter(|ch| is_legal_xml_char(*ch))
            .map(|ch| ch.to_string());
    }
    match content {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "apos" => Some("'".to_string()),
        "quot" => Some("\"".to_string()),
        _ => None,
    }
}

fn numeric_char_ref_code(content: &str) -> Option<u32> {
    if let Some(hex) = content
        .strip_prefix("#x")
        .or_else(|| content.strip_prefix("#X"))
    {
        if hex.is_empty() || hex.len() > 8 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        return u32::from_str_radix(hex, 16).ok();
    }
    let decimal = content.strip_prefix('#')?;
    if decimal.is_empty()
        || decimal.len() > 10
        || !decimal.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    decimal.parse::<u32>().ok()
}

fn is_legal_xml_char(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\r'
            | '\u{20}'..='\u{D7FF}'
            | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..='\u{10FFFF}'
    )
}

fn xml_error(name: &str, err: impl Display) -> OdtError {
    OdtError::Xml {
        name: name.to_string(),
        message: err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use word_core::{InlineNoteReference, NoteKind, Style, StyleKind};

    const SAMPLE_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 0, 1, 0, 0, 5, 0, 1,
        13, 10, 45, 180, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn paragraph_block(text: &str) -> Block {
        Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![Inline::text(text)],
        })
    }

    fn writer_text_test_package(definitions: &str, defaults: &str, body: &str) -> Vec<u8> {
        let namespaces = concat!(
            r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
            r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
            r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
            r#"xmlns:f="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" "#,
            r#"xmlns:lo="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0""#,
        );
        let content = format!(
            r#"<office:document-content {namespaces}><office:automatic-styles>{definitions}</office:automatic-styles>
                <office:body><office:text><text:p>{body}</text:p></office:text></office:body></office:document-content>"#
        );
        let styles = format!(
            "<office:document-styles {namespaces}><office:styles>{defaults}</office:styles></office:document-styles>"
        );
        test_package_with_content_and_styles(&content, &styles)
    }

    #[test]
    fn writer_bold_color_and_highlight_round_trip_as_inline_formatting() {
        let definitions = concat!(
            r#"<style:style style:name="T1" style:family="text"><style:text-properties f:font-weight="bold"/></style:style>"#,
            r##"<style:style style:name="T2" style:family="text"><style:text-properties f:color="#1D4ED8" lo:opacity="100%"/></style:style>"##,
            r##"<style:style style:name="T3" style:family="text"><style:text-properties f:background-color="#fff3bf" lo:char-shading-value="0"/></style:style>"##,
        );
        let body = concat!(
            r#"Before <text:span text:style-name="T1">bold</text:span> "#,
            r#"<text:span text:style-name="T2">blue</text:span> "#,
            r#"<text:span text:style-name="T3">highlight</text:span> after"#,
        );
        let parsed = read_odt_bytes(&writer_text_test_package(definitions, "", body)).unwrap();
        let mut bold = Inline::text("bold");
        bold.marks = vec![InlineMark::Bold];
        let mut blue = Inline::text("blue");
        blue.style.text_color = Some("#1d4ed8".to_string());
        let mut highlight = Inline::text("highlight");
        highlight.style.highlight_color = Some("#fff3bf".to_string());
        let [Block::Paragraph(paragraph)] = parsed.sections[0].blocks.as_slice() else {
            panic!("expected the formatted authoring paragraph");
        };
        assert_eq!(
            paragraph.inlines,
            [
                Inline::text("Before "),
                bold,
                Inline::text(" "),
                blue,
                Inline::text(" "),
                highlight,
                Inline::text(" after"),
            ],
        );
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let reopened = read_odt_bytes(&write_odt_bytes(&parsed).unwrap()).unwrap();
        assert_eq!(parsed.sections[0].blocks, reopened.sections[0].blocks);
    }

    #[test]
    fn writer_styles_with_unmodeled_effects_keep_visible_text_without_partial_formatting() {
        let bold = r#"<style:style style:name="T1" style:family="text"><style:text-properties f:font-weight="bold"/></style:style>"#;
        let text_default = r##"<style:default-style style:family="text"><style:text-properties f:color="#0000ff"/></style:default-style>"##;
        let additional_properties = [
            r#"f:font-style="italic""#,
            r##"f:color="#1d4ed8" lo:opacity="50%""##,
            r#"lo:opacity="100%""#,
            r#"lo:char-shading-value="0""#,
            r##"f:background-color="#fff3bf" lo:char-shading-value="16""##,
            r#"f:color="transparent""#,
            r#"style:text-display="none""#,
            r#"xmlns:fake="urn:other" fake:color="red""#,
        ];
        let mut definitions: Vec<_> = additional_properties
            .into_iter()
            .map(|extra| bold.replace("f:font-weight=", &format!("{extra} f:font-weight=")))
            .map(|definition| (definition, ""))
            .collect();
        definitions.extend([
            (format!("{bold}{bold}"), ""),
            (bold.to_string(), bold),
            (bold.to_string(), text_default),
            (
                bold.replace(
                    r#"style:family="text""#,
                    r#"style:family="text" style:parent-style-name="Emphasis""#,
                ),
                "",
            ),
            (
                bold.replace("</style:style>", "<style:text-properties/></style:style>"),
                "",
            ),
        ]);
        let body = r#"<text:span text:style-name="T1">Visible</text:span> <text:span text:style-name="900w-i">italic</text:span>"#;
        for (definition, defaults) in definitions {
            let parsed =
                read_odt_bytes(&writer_text_test_package(&definition, defaults, body)).unwrap();
            let [Block::Paragraph(paragraph)] = parsed.sections[0].blocks.as_slice() else {
                panic!("expected the visible text");
            };
            let mut italic = Inline::text("italic");
            italic.marks = vec![InlineMark::Italic];
            assert_eq!(
                paragraph.inlines,
                [Inline::text("Visible"), Inline::text(" "), italic],
                "{definition}"
            );
            assert!(
                parsed
                    .warnings
                    .iter()
                    .any(|warning| warning.code == "odt_unsupported_text_style"),
                "{definition}"
            );
        }
    }

    #[test]
    fn writer_enforces_default_expanded_limit_for_five_and_six_large_images() {
        // A valid 1×1 PNG with a large, compressible ancillary text chunk.
        let mut png = SAMPLE_PNG[..SAMPLE_PNG.len() - 12].to_vec();
        let chunk_len = 6 * 1024 * 1024;
        png.extend_from_slice(&(chunk_len as u32).to_be_bytes());
        let type_offset = png.len();
        png.extend_from_slice(b"tEXtPadding\0");
        png.resize(type_offset + 4 + chunk_len, b'x');
        let mut crc = !0_u32;
        for &byte in &png[type_offset..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (0_u32.wrapping_sub(crc & 1)));
            }
        }
        png.extend_from_slice(&(!crc).to_be_bytes());
        png.extend_from_slice(&SAMPLE_PNG[SAMPLE_PNG.len() - 12..]);

        let mut document = Document::new_untitled();
        let add_image = |document: &mut Document, index| {
            let id = format!("large-{index}.png");
            document.assets.insert(
                id.clone(),
                AssetRef {
                    id: id.clone(),
                    media_type: "image/png".to_string(),
                    byte_len: png.len(),
                    bytes: png.clone(),
                    original_name: None,
                },
            );
            document.sections[0].blocks.push(Block::Image(ImageBlock {
                asset_id: id,
                presentation: Default::default(),
                alt_text: None,
            }));
        };
        for index in 0..5 {
            add_image(&mut document, index);
        }
        let bytes = write_odt_bytes(&document).expect("five large images fit");
        let reopened =
            read_odt_bytes(&bytes).expect("writer output reopens under the default limits");
        assert_eq!(reopened.assets.len(), 5);
        add_image(&mut document, 5);
        assert!(matches!(
            write_odt_bytes(&document),
            Err(OdtError::ExpandedSizeTooLarge)
        ));
    }

    #[test]
    fn writer_refuses_oversized_escaped_content_xml() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![paragraph_block(&"&".repeat(2 * 1024 * 1024))];
        assert!(
            matches!(write_odt_bytes(&document), Err(OdtError::EntryTooLarge { name }) if name == "content.xml")
        );
    }

    #[test]
    fn writer_uses_the_caller_package_limit() {
        let limits = PackageLimits {
            max_package_size: 100,
            ..Default::default()
        };
        assert!(matches!(
            write_odt_bytes_with_limits(&Document::new_untitled(), limits),
            Err(OdtError::PackageTooLarge)
        ));
    }

    #[test]
    fn generated_odt_round_trips_mvp_blocks_and_multilingual_text() {
        let document = sample_document();

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let content = content_xml_from_package(&bytes);
        assert!(content.contains("<table:table-column table:number-columns-repeated=\"2\"/>"));
        assert!(content.contains("<text:line-break/>Synthetic caption</text:p>"));
        let parsed = read_odt_bytes(&bytes).expect("read should succeed");

        assert_eq!(parsed.meta.title, "ODT MVP Sample");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.sections[0].blocks.len(), 5);
        assert_eq!(
            parsed
                .style(&StyleId::from("caption"))
                .map(|style| style.name.as_str()),
            Some("Caption")
        );

        let Block::Heading(heading) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a heading");
        };
        assert_eq!(heading.level, 1);

        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[1] else {
            panic!("second block should be a paragraph");
        };
        assert_eq!(paragraph.style.as_str(), "caption");
        assert_eq!(paragraph.inlines[0].marks, vec![InlineMark::Bold]);
        assert_eq!(
            paragraph.inlines[1].marks,
            vec![InlineMark::Italic, InlineMark::Underline]
        );
        assert_eq!(
            paragraph.inlines[1].link.as_deref(),
            Some("https://example.invalid/reference")
        );
        assert!(paragraph
            .inlines
            .iter()
            .any(|inline| inline.text.contains("العربية")));
        assert!(paragraph
            .inlines
            .iter()
            .any(|inline| inline.text.contains("中文")));

        let Block::List(list) = &parsed.sections[0].blocks[2] else {
            panic!("third block should be a list");
        };
        assert_eq!(list.items.len(), 2);
        assert_eq!(
            parsed
                .lists
                .get(&list.definition_id)
                .map(|definition| definition.ordered),
            Some(false)
        );

        let Block::Table(table) = &parsed.sections[0].blocks[3] else {
            panic!("fourth block should be a table");
        };
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].cells.len(), 2);

        let Block::Image(image) = &parsed.sections[0].blocks[4] else {
            panic!("fifth block should be an image");
        };
        assert_eq!(image.alt_text.as_deref(), Some("Synthetic sample image"));
        assert_eq!(image.presentation.alignment, ImageAlignment::Center);
        assert_eq!(image.presentation.scale_percent, 75);
        assert_eq!(
            image.presentation.caption.as_deref(),
            Some("Synthetic caption")
        );
        let asset = parsed
            .assets
            .get(&image.asset_id)
            .expect("image asset should be present");
        assert_eq!(image.asset_id, "image-1.png");
        assert_eq!(asset.media_type, "image/png");
        assert_eq!(asset.bytes, SAMPLE_PNG);
        assert_eq!(asset.original_name, None);
        assert!(!parsed.assets.contains_key("sample.png"));

        let reparsed =
            read_odt_bytes(&write_odt_bytes(&parsed).expect("rewrite should succeed")).unwrap();
        assert_eq!(
            reparsed.sections[0].blocks.len(),
            parsed.sections[0].blocks.len()
        );
    }

    #[test]
    fn traversal_entry_is_rejected() {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        let options = SimpleFileOptions::default();
        writer
            .start_file("../content.xml", options)
            .expect("test zip file should start");
        writer
            .write_all(b"<office:document-content/>")
            .expect("test zip file should write");
        let bytes = writer
            .finish()
            .expect("test zip should finish")
            .into_inner();

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("unsafe path should fail");

        assert!(matches!(err, OdtError::UnsafePath { .. }));
    }

    #[test]
    fn empty_safe_directory_entries_are_accepted() {
        let package = test_package_with_text_body("<text:p>Text</text:p>");
        let mut writer = ZipWriter::new_append(Cursor::new(package)).unwrap();
        for directory in ["Configurations2/", "Configurations2/menubar/", "Pictures/"] {
            writer
                .add_directory(directory, SimpleFileOptions::default())
                .unwrap();
        }
        let bytes = writer.finish().unwrap().into_inner();
        let document = read_odt_bytes(&bytes).expect("ordinary empty directories are permitted");
        assert_eq!(document.sections[0].blocks, vec![paragraph_block("Text")]);
    }

    #[test]
    fn invalid_directory_entries_are_rejected() {
        for (directory, data) in [
            ("../", b"".as_slice()),
            ("folder//", b"".as_slice()),
            ("folder/", b"Unexpected content".as_slice()),
        ] {
            let package = test_package_with_text_body("<text:p>Text</text:p>");
            let mut writer = ZipWriter::new_append(Cursor::new(package)).unwrap();
            if data.is_empty() {
                writer
                    .add_directory(directory, SimpleFileOptions::default())
                    .unwrap();
            } else {
                writer
                    .start_file(directory, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(data).unwrap();
            }
            let bytes = writer.finish().unwrap().into_inner();
            let err = validate_odt_package(&bytes, PackageLimits::default())
                .expect_err("invalid directory entries are rejected");
            if data.is_empty() {
                assert!(matches!(err, OdtError::UnsafePath { .. }), "{err:?}");
            } else {
                assert!(matches!(err, OdtError::NonEmptyDirectory { .. }), "{err:?}");
            }
        }
    }

    #[test]
    fn xml_entity_declaration_is_rejected() {
        let bytes = test_package_with_content(
            r#"<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><office:document-content/>"#,
        );

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("entity declaration should fail");

        assert!(matches!(err, OdtError::XmlEntityDeclaration { .. }));
    }

    #[test]
    fn oversized_image_entry_is_rejected() {
        let bytes = test_package_with_image(vec![1, 2, 3, 4, 5]);
        let limits = PackageLimits {
            max_image_size: 4,
            ..PackageLimits::default()
        };

        let err = validate_odt_package(&bytes, limits).expect_err("oversized image should fail");

        assert!(matches!(err, OdtError::ImageTooLarge { .. }));
    }

    #[test]
    fn unsupported_image_payload_type_is_rejected() {
        let bytes = test_package_with_image(b"<svg><script/></svg>".to_vec());

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("svg payload should fail");

        assert!(matches!(err, OdtError::UnsupportedImageType { .. }));
    }

    #[test]
    fn decompression_bomb_with_lying_size_is_rejected() {
        let payload: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();

        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file(
                "mimetype",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(ODT_MIME_TYPE.as_bytes()).unwrap();
        writer
            .start_file(
                "content.xml",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(&payload).unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();

        patch_entry_uncompressed_size(&mut bytes, "content.xml", 16);

        let limits = PackageLimits {
            max_entry_size: 4096,
            max_total_expanded_size: 1024 * 1024,
            ..PackageLimits::default()
        };

        let err = validate_odt_package(&bytes, limits).expect_err("zip bomb should fail");
        assert!(
            matches!(&err, OdtError::Io(err) if err.kind() == std::io::ErrorKind::InvalidData),
            "{err:?}"
        );

        let err =
            read_odt_bytes_with_limits(&bytes, limits).expect_err("zip bomb read should fail");
        assert!(
            matches!(&err, OdtError::Io(err) if err.kind() == std::io::ErrorKind::InvalidData),
            "{err:?}"
        );
    }

    #[test]
    fn doctype_substring_in_comment_is_accepted() {
        let content = "<?xml version=\"1.0\"?>\
            <office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\">\
            <!-- doctype notes --><office:body/></office:document-content>";

        let bytes = test_package_with_content(content);

        validate_odt_package(&bytes, PackageLimits::default())
            .expect("benign doctype substring should pass");
    }

    #[test]
    fn oversized_png_dimensions_are_rejected() {
        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82];
        png.extend_from_slice(&20000u32.to_be_bytes());
        png.extend_from_slice(&20000u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);

        let bytes = test_package_with_image(png);

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("oversized png dimensions should fail");

        assert!(matches!(err, OdtError::UnsupportedImageType { .. }));
    }

    #[test]
    fn escape_xml_drops_xml_illegal_control_characters() {
        let escaped = escape_xml("a\u{c}b\u{7f}c\u{fffe}d&#e\t\n\r<f>\"'");

        assert_eq!(escaped, "ab\u{7f}cd&amp;#e\t\n\r&lt;f&gt;&quot;&apos;");
        assert!(escaped.chars().all(is_legal_xml_char));
        assert!(!escaped.contains('\u{c}'));
    }

    #[test]
    fn valid_jpeg_dimensions_pass_dimension_cap() {
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend_from_slice(&[0xff, 0xe0, 0x00, 0x10]);
        jpeg.extend_from_slice(b"JFIF\x00");
        jpeg.extend_from_slice(&[0x01, 0x02, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xc0, 0x00, 0x0b, 0x08]);
        jpeg.extend_from_slice(&16u16.to_be_bytes());
        jpeg.extend_from_slice(&32u16.to_be_bytes());
        jpeg.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0x12, 0x34]);

        let mut padded = jpeg.clone();
        padded.insert(2, 0xff);
        padded.insert(21, 0xff);
        for bytes in [jpeg, padded] {
            assert!(matches!(
                image_pixel_dimensions(&bytes),
                ImageDimensions::Known(32, 16)
            ));
            let mut document = Document::new_untitled();
            let id = "dimensions.jpg".to_string();
            document.assets.insert(
                id.clone(),
                AssetRef {
                    id: id.clone(),
                    media_type: "image/jpeg".to_string(),
                    byte_len: bytes.len(),
                    bytes: bytes.clone(),
                    original_name: None,
                },
            );
            document.sections[0].blocks.push(Block::Image(ImageBlock {
                asset_id: id,
                presentation: Default::default(),
                alt_text: None,
            }));
            let package = write_odt_bytes(&document).expect("JPEG can be written");
            let reopened = read_odt_bytes(&package).expect("JPEG can be reopened");
            let asset = reopened
                .assets
                .values()
                .next()
                .expect("JPEG asset is retained");
            assert_eq!(asset.media_type, "image/jpeg");
            assert_eq!(asset.bytes, bytes);
        }
    }

    #[test]
    fn oversized_jpeg_dimensions_are_rejected() {
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend_from_slice(&[0xff, 0xc0, 0x00, 0x0b, 0x08]);
        jpeg.extend_from_slice(&20000u16.to_be_bytes());
        jpeg.extend_from_slice(&20000u16.to_be_bytes());
        jpeg.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00]);

        let bytes = test_package_with_image(jpeg);

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("oversized jpeg dimensions should fail");

        assert!(matches!(err, OdtError::UnsupportedImageType { .. }));
    }

    #[test]
    fn jpeg_with_lying_appn_length_is_rejected() {
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend_from_slice(&[0xff, 0xe0, 0x00, 0x40]);
        jpeg.extend_from_slice(b"JFIF\x00");
        jpeg.extend_from_slice(&[0xff, 0xc0, 0x00, 0x0b, 0x08]);
        jpeg.extend_from_slice(&16u16.to_be_bytes());
        jpeg.extend_from_slice(&16u16.to_be_bytes());
        jpeg.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);

        assert!(matches!(
            image_pixel_dimensions(&jpeg),
            ImageDimensions::Malformed
        ));

        let bytes = test_package_with_image(jpeg);

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("lying APPn length should fail");

        assert!(matches!(err, OdtError::UnsupportedImageType { .. }));
    }

    #[test]
    fn huge_vp8x_webp_canvas_is_rejected() {
        let payload = [0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0x0f, 0x00, 0x00];
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&(4 + 8 + payload.len() as u32).to_le_bytes());
        webp.extend_from_slice(b"WEBP");
        webp.extend_from_slice(b"VP8X");
        webp.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        webp.extend_from_slice(&payload);

        assert!(matches!(
            image_pixel_dimensions(&webp),
            ImageDimensions::Known(16_777_216, 16)
        ));

        let bytes = test_package_with_image(webp);

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("huge webp canvas should fail");

        assert!(matches!(err, OdtError::UnsupportedImageType { .. }));
    }

    #[test]
    fn normal_vp8l_webp_passes_dimension_cap() {
        let payload = [0x2f, 0x1f, 0xc0, 0x07, 0x00];
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&(4 + 8 + payload.len() as u32 + 1).to_le_bytes());
        webp.extend_from_slice(b"WEBP");
        webp.extend_from_slice(b"VP8L");
        webp.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        webp.extend_from_slice(&payload);
        webp.push(0x00);

        assert!(matches!(
            image_pixel_dimensions(&webp),
            ImageDimensions::Known(32, 32)
        ));

        let bytes = test_package_with_image(webp);
        validate_odt_package(&bytes, PackageLimits::default()).expect("small webp should pass");
    }

    #[test]
    fn unparseable_webp_is_rejected() {
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&(4 + 8 + 4u32).to_le_bytes());
        webp.extend_from_slice(b"WEBP");
        webp.extend_from_slice(b"XXXX");
        webp.extend_from_slice(&4u32.to_le_bytes());
        webp.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);

        assert!(matches!(
            image_pixel_dimensions(&webp),
            ImageDimensions::Malformed
        ));
    }

    fn window_search_from(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    fn patch_entry_uncompressed_size(bytes: &mut [u8], target_name: &str, lie: u32) {
        let lie_bytes = lie.to_le_bytes();
        let local_sig = [0x50u8, 0x4b, 0x03, 0x04];
        let mut start = 0;
        while let Some(offset) = window_search_from(&bytes[start..], &local_sig) {
            let header = start + offset;
            if bytes.len() >= header + 30 {
                let name_len =
                    u16::from_le_bytes([bytes[header + 26], bytes[header + 27]]) as usize;
                let name_start = header + 30;
                if name_start + name_len <= bytes.len()
                    && &bytes[name_start..name_start + name_len] == target_name.as_bytes()
                {
                    bytes[header + 22..header + 26].copy_from_slice(&lie_bytes);
                }
            }
            start = header + 4;
        }
        let central_sig = [0x50u8, 0x4b, 0x01, 0x02];
        start = 0;
        while let Some(offset) = window_search_from(&bytes[start..], &central_sig) {
            let header = start + offset;
            if bytes.len() >= header + 46 {
                let name_len =
                    u16::from_le_bytes([bytes[header + 28], bytes[header + 29]]) as usize;
                let name_start = header + 46;
                if name_start + name_len <= bytes.len()
                    && &bytes[name_start..name_start + name_len] == target_name.as_bytes()
                {
                    bytes[header + 24..header + 28].copy_from_slice(&lie_bytes);
                }
            }
            start = header + 4;
        }
    }

    #[test]
    fn missing_mimetype_is_rejected() {
        let bytes = test_package_without_mimetype(
            r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"/>"#,
        );

        let err = validate_odt_package(&bytes, PackageLimits::default())
            .expect_err("missing mimetype should fail");

        assert!(matches!(err, OdtError::InvalidMimeType));
    }

    #[test]
    fn package_size_limit_is_enforced() {
        let bytes = test_package_with_content(
            r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"/>"#,
        );
        let limits = PackageLimits {
            max_package_size: bytes.len() as u64 - 1,
            ..PackageLimits::default()
        };

        let err = validate_odt_package(&bytes, limits).expect_err("oversized package should fail");

        assert!(matches!(err, OdtError::PackageTooLarge));
    }

    #[test]
    fn path_depth_limit_is_enforced() {
        let bytes = test_package_with_content(
            r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"/>"#,
        );
        let limits = PackageLimits {
            max_path_depth: 0,
            ..PackageLimits::default()
        };

        let err = validate_odt_package(&bytes, limits).expect_err("deep path should fail");

        assert!(matches!(err, OdtError::PathTooDeep { .. }));
    }

    #[test]
    fn numeric_character_references_import_into_text() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text>
                <text:p>caf&#233; &#x4e2d; &#8212; &amp; &unknown;</text:p>
              </office:text></office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        assert_eq!(
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>(),
            "café 中 — & "
        );
    }

    #[test]
    fn numeric_character_references_import_into_header_text() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text><text:p>Body</text:p></office:text></office:body>
            </office:document-content>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-styles
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
              office:version="1.3">
              <office:master-styles>
                <style:master-page>
                  <style:header>
                    <text:p>caf&#233; &#x4e2d; &#8212;</text:p>
                  </style:header>
                </style:master-page>
              </office:master-styles>
            </office:document-styles>"#;

        let parsed =
            read_odt_bytes(&test_package_with_content_and_styles(content, styles)).unwrap();

        let header = &parsed.sections[0].page_regions.header;
        assert!(!header.read_only);
        let PageRegionBlock::Paragraph(paragraph) = &header.blocks[0];
        assert_eq!(
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>(),
            "café 中 —"
        );
    }

    #[test]
    fn generated_odt_round_trips_numeric_character_references_and_ampersand() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![paragraph_block("caf\u{e9} \u{4e2d} \u{2014} & <tag>")];

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let parsed = read_odt_bytes(&bytes).expect("read should succeed");

        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        assert_eq!(
            paragraph.inlines[0].text,
            "caf\u{e9} \u{4e2d} \u{2014} & <tag>"
        );
    }

    #[test]
    fn odt_resave_keeps_explicit_line_breaks_and_adjacent_links() {
        let package = test_package_with_text_body(concat!(
            r#"<text:p xmlns:xlink="http://www.w3.org/1999/xlink">Contents<text:line-break/>"#,
            r#"<text:a xlink:href="https://example.invalid/heading"><text:span text:style-name="900w-b">First<text:line-break/>Second</text:span></text:a>"#,
            r#"<text:line-break/><text:line-break/>Last<text:line-break/></text:p>"#,
        ));
        let imported = read_odt_bytes(&package).unwrap();
        let Block::Paragraph(paragraph) = &imported.sections[0].blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(paragraph.inlines[0].text, "Contents\n");
        assert_eq!(paragraph.inlines[1].text, "First\nSecond");
        assert_eq!(paragraph.inlines[1].marks, vec![InlineMark::Bold]);
        assert_eq!(
            paragraph.inlines[1].link.as_deref(),
            Some("https://example.invalid/heading"),
        );
        assert_eq!(paragraph.inlines[2].text, "\n\nLast\n");

        let saved = write_odt_bytes(&imported).unwrap();
        let xml = content_xml_from_package(&saved);
        assert!(xml.contains(concat!(
            r#"Contents<text:line-break/><text:a xlink:href="https://example.invalid/heading">"#,
            r#"<text:span text:style-name="900w-b">First<text:line-break/>Second</text:span></text:a>"#,
            r#"<text:line-break/><text:line-break/>Last<text:line-break/>"#,
        )));
        let reopened = read_odt_bytes(&saved).unwrap();
        assert_eq!(reopened.sections[0].blocks, imported.sections[0].blocks);
        assert!(reopened.warnings.is_empty());
    }

    #[test]
    fn odt_writes_all_model_line_endings_as_single_breaks() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![paragraph_block("A\r\nB\rC\nD & <text:line-break/>")];
        let saved = write_odt_bytes(&document).unwrap();
        let xml = content_xml_from_package(&saved);
        assert!(xml.contains(concat!(
            "A<text:line-break/>B<text:line-break/>C<text:line-break/>",
            "D &amp; &lt;text:line-break/&gt;",
        )));
        let reopened = read_odt_bytes(&saved).unwrap();
        assert_eq!(
            reopened.sections[0].blocks,
            vec![paragraph_block("A\nB\nC\nD & <text:line-break/>")]
        );
    }

    #[test]
    fn unsupported_odt_element_imports_with_warning() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text>
                <text:p>Visible text</text:p>
                <text:unknown-element>Unsupported payload</text:unknown-element>
              </office:text></office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert_eq!(parsed.sections[0].blocks.len(), 1);
        assert!(!parsed.sections[0].blocks.iter().any(
            |block| matches!(block, Block::Paragraph(paragraph) if paragraph
                .inlines
                .iter()
                .any(|inline| inline.text.contains("Unsupported payload")))
        ));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_element"));
    }

    #[test]
    fn foreign_section_keeps_supported_blocks_in_order_and_reports_flattening() {
        let package = test_package_with_text_body(
            r#"<text:p>Before</text:p><text:section text:name="foreign">
                <text:p>Section text</text:p><text:section text:name="nested">
                  <text:p/><text:p>Nested text</text:p>
                </text:section></text:section><text:p>After</text:p>"#,
        );
        let parsed = read_odt_bytes(&package).expect("foreign section parses");
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(parsed.warnings[0].code, "odt_section_flattened");
        let blocks = &parsed.sections[0].blocks;
        assert_eq!(blocks.len(), 5);
        for (block, expected) in
            blocks
                .iter()
                .zip(["Before", "Section text", "", "Nested text", "After"])
        {
            let Block::Paragraph(paragraph) = block else {
                panic!("expected a paragraph")
            };
            assert_eq!(
                paragraph
                    .inlines
                    .iter()
                    .map(|inline| inline.text.as_str())
                    .collect::<String>(),
                expected
            );
        }
        let rewritten = write_odt_bytes(&parsed).expect("supported content can be saved as a copy");
        let reopened = read_odt_bytes(&rewritten).expect("copy reopens");
        assert_eq!(reopened.sections[0].blocks, *blocks);
    }

    #[test]
    fn hidden_or_conditional_sections_omit_their_entire_subtree() {
        let package = test_package_with_text_body(
            r#"<text:p>Public before</text:p>
               <text:section text:display="true" text:visibility="visible" text:is-hidden="false">
                 <text:p>Public section</text:p>
                 <text:section text:display="none">
                   <text:p>Private explicitly hidden</text:p>
                   <text:section text:display="true"><text:p>Private nested</text:p></text:section>
                 </text:section>
                 <text:section text:display="condition"><text:p>Private display condition</text:p></text:section>
                 <text:section text:condition="ooow:condition"><text:p>Private condition expression</text:p></text:section>
                 <text:section text:visibility="hidden"><text:p>Private visibility</text:p></text:section>
                 <text:section text:is-hidden="true"><text:p>Private cached visibility</text:p></text:section>
                 <alias:section xmlns:alias="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
                   xmlns:other="urn:example" other:display="true" alias:display="none">
                   <text:p>Private alias</text:p>
                 </alias:section>
                 <text:section text:visibility="unknown"/>
                 <text:section><text:p>Public nested</text:p></text:section>
               </text:section>
               <text:p>Public after</text:p>"#,
        );
        let parsed = read_odt_bytes(&package).expect("section controls are supported");
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_section_flattened"));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_hidden_section_omitted"));
        assert_eq!(
            parsed.sections[0].blocks,
            vec![
                paragraph_block("Public before"),
                paragraph_block("Public section"),
                paragraph_block("Public nested"),
                paragraph_block("Public after"),
            ]
        );
        let rewritten = write_odt_bytes(&parsed).expect("visible copy can be saved");
        assert!(!content_xml_from_package(&rewritten).contains("Private"));
    }

    #[test]
    fn omitted_sections_keep_private_review_bodies_and_anchors_out_of_the_model() {
        let package = test_package_with_text_body(
            r#"<text:p><office:annotation office:name="public-range"><text:p>Public review</text:p>
                 <text:section text:display="none"><text:p>Private embedded review text</text:p></text:section>
               </office:annotation>Public first anchor</text:p>
               <text:p><office:annotation office:name="reused"><text:p>Standalone point</text:p></office:annotation>Public middle</text:p>
               <text:section text:display="none">
                 <text:p><office:annotation office:name="private-range" word900:comment-id="cmt-import-1">
                 <text:p>Private comment</text:p></office:annotation>Private anchor<office:annotation-end office:name="private-range"/></text:p>
                 <text:p><office:annotation office:name="reused"><text:p>Private crossing comment</text:p></office:annotation>Private crossing anchor</text:p>
               </text:section>
               <text:p>Public final anchor<office:annotation-end office:name="public-range"/>Public suffix<office:annotation-end office:name="reused"/></text:p>
               <text:p><office:annotation office:name="closes-hidden"><text:p>Review without a supported end</text:p></office:annotation>Public before hidden end</text:p>
               <text:section text:condition="ooow:condition"><text:p>Private end<office:annotation-end office:name="closes-hidden"/></text:p></text:section>
               <text:p>Public after hidden end</text:p>"#,
        );
        let parsed = read_odt_bytes(&package).expect("section controls are supported");
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_hidden_section_omitted"));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unanchored_comment"));
        assert_eq!(parsed.comments.len(), 1);
        assert_eq!(parsed.comments["cmt-import-1"].body, "Public review");
        let mut anchored_text = String::new();
        for block in &parsed.sections[0].blocks {
            let Block::Paragraph(paragraph) = block else {
                panic!("expected a paragraph")
            };
            for inline in &paragraph.inlines {
                assert!(!inline.text.contains("Private"));
                if !inline.comment_ids.is_empty() {
                    assert_eq!(inline.comment_ids, ["cmt-import-1"]);
                    anchored_text.push_str(&inline.text);
                    anchored_text.push('|');
                }
            }
        }
        assert_eq!(
            anchored_text,
            "Public first anchor|Public middle|Public final anchor|"
        );
    }

    #[test]
    fn leading_page_break_preserves_blank_pages_without_eating_ordinary_paragraphs() {
        let empty = Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![],
        });
        for prefix in [vec![], vec![empty], vec![Block::PageBreak]] {
            let mut document = Document::new_untitled();
            let blocks = &mut document.sections[0].blocks;
            *blocks = prefix;
            blocks.extend([Block::PageBreak, paragraph_block("Later")]);
            let bytes = write_odt_bytes(&document).unwrap();
            let content = content_xml_from_package(&bytes);
            assert_eq!(
                content.contains(BLANK_START_STYLE),
                starts_with_page_break(&document)
            );
            let parsed = read_odt_bytes(&bytes).unwrap();
            assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
            assert!(parsed.warnings.is_empty());
            if starts_with_page_break(&document) {
                let edited = content.replace(
                    r#"<text:p text:style-name="Word900BlankStart"/>"#,
                    r#"<text:p text:style-name="Word900BlankStart">Cover</text:p>"#,
                );
                let styles = render_styles_xml(&document);
                let edited =
                    read_odt_bytes(&test_package_with_content_and_styles(&edited, &styles))
                        .unwrap();
                assert!(matches!(edited.sections[0].blocks.first(),
                    Some(Block::Paragraph(p)) if p.inlines == [Inline::text("Cover")]));
            }
        }
    }

    #[test]
    fn page_break_round_trips_as_block() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            paragraph_block("Before"),
            Block::PageBreak,
            Block::Heading(Heading {
                bookmark_id: Some("bm-middle".to_string()),
                level: 2,
                inlines: vec![Inline::text("Middle")],
            }),
            Block::PageBreak,
            Block::PageBreak,
            paragraph_block("After"),
            Block::PageBreak,
        ];

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let content = content_xml_from_package(&bytes);
        assert_eq!(
            content
                .matches(r#"<text:p text:style-name="Word900PageBreak"/>"#)
                .count(),
            4
        );
        assert!(!content.contains("text:soft-page-break"));
        let parsed = read_odt_bytes(&bytes).expect("explicit breaks should reopen");
        assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn odt_style_breaks_preserve_paragraphs_and_headings() {
        let content = r#"<office:document-content
          xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
          xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
          xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
          xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3">
          <office:automatic-styles>
            <style:style style:name="HeadingBreak" style:family="paragraph" style:parent-style-name="SharedBreak"/>
            <style:style style:name="NoBreak" style:family="paragraph" style:parent-style-name="SharedBreak">
              <style:paragraph-properties fo:break-before="auto"/>
            </style:style>
            <style:style style:name="PAfter" style:family="paragraph">
              <style:paragraph-properties fo:break-after="page"/>
            </style:style>
          </office:automatic-styles><office:body><office:text text:use-soft-page-breaks="true">
            <text:p text:style-name="PAfter">Before<text:soft-page-break/> end</text:p>
            <text:p text:style-name="NoBreak">Next page</text:p>
            <text:soft-page-break/>
            <text:h text:style-name="HeadingBreak" text:outline-level="2">A heading</text:h>
            <text:p text:style-name="PAfter">One shared boundary</text:p>
            <text:p text:style-name="SharedBreak"/>
            <text:p text:style-name="Word900PageBreak">Text typed in the carrier</text:p>
            <text:p text:style-name="Word900PageBreak"/>
          </office:text></office:body></office:document-content>"#;
        let styles = format!(
            r#"<office:document-styles
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
              xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.3">
              <office:styles>
                <style:style style:name="SharedBreak" style:family="paragraph">
                  <style:paragraph-properties fo:break-before="page"/>
                </style:style>
                {}
              </office:styles></office:document-styles>"#,
            render_page_break_style()
        );
        let parsed = read_odt_bytes(&test_package_with_content_and_styles(content, &styles))
            .expect("Writer layout should import");
        let blocks = &parsed.sections[0].blocks;
        let [Block::Paragraph(before), Block::PageBreak, Block::Paragraph(next), Block::PageBreak, Block::Heading(heading), Block::Paragraph(shared), Block::PageBreak, Block::Paragraph(empty), Block::PageBreak, Block::Paragraph(carrier), Block::PageBreak] =
            blocks.as_slice()
        else {
            panic!("expected text interleaved with explicit page breaks: {blocks:?}");
        };
        assert_eq!(before.inlines, [Inline::text("Before end")]);
        assert_eq!(next.inlines, [Inline::text("Next page")]);
        assert_eq!(heading.inlines, [Inline::text("A heading")]);
        assert_eq!(heading.level, 2);
        assert_eq!(shared.inlines, [Inline::text("One shared boundary")]);
        assert!(empty.inlines.is_empty());
        assert_eq!(carrier.inlines, [Inline::text("Text typed in the carrier")]);
        assert_eq!(carrier.style.as_str(), "body");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let reopened = read_odt_bytes(&write_odt_bytes(&parsed).expect("rewrite should succeed"))
            .expect("rewritten breaks should reopen");
        assert_eq!(reopened.sections[0].blocks, *blocks);
    }

    #[test]
    fn legacy_900word_but_not_writer_soft_breaks_import_as_blocks() {
        let content = r#"<office:document-content
          xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
          xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3">
          <office:body><office:text><text:p>Before</text:p><text:soft-page-break/>
          <text:p>After<text:soft-page-break/> page</text:p></office:text></office:body>
          </office:document-content>"#;
        let foreign = read_odt_bytes(&test_package_with_content(content)).unwrap();
        assert_eq!(
            foreign.sections[0].blocks,
            [paragraph_block("Before"), paragraph_block("After page")]
        );
        assert!(foreign.warnings.is_empty());

        for declared_layout in [false, true] {
            let content = if declared_layout {
                content.replace(
                    "<office:text>",
                    r#"<office:text text:use-soft-page-breaks="true">"#,
                )
            } else {
                content.to_string()
            };
            let mut writer =
                ZipWriter::new_append(Cursor::new(test_package_with_content(&content))).unwrap();
            writer.start_file("meta.xml", deflated_options()).unwrap();
            writer.write_all(br#"<office:document-meta
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"
              xmlns:dc="http://purl.org/dc/elements/1.1/">
              <office:meta><dc:title>Old &amp; local</dc:title><meta:generator>900Word</meta:generator>
              </office:meta></office:document-meta>"#).unwrap();
            let bytes = writer.finish().unwrap().into_inner();
            let parsed = read_odt_bytes(&bytes).expect("old package should read");
            assert_eq!(parsed.meta.title, "Old & local");
            if declared_layout {
                assert_eq!(parsed.sections[0].blocks, foreign.sections[0].blocks);
            } else {
                assert_eq!(
                    parsed.sections[0].blocks,
                    [
                        paragraph_block("Before"),
                        Block::PageBreak,
                        paragraph_block("After page")
                    ]
                );
            }
        }
    }

    #[test]
    fn page_setup_round_trips_as_content_layout_metadata() {
        let mut document = Document::new_untitled();
        document.sections[0].page = PageSetup {
            width_mm: 148,
            height_mm: 210,
            margin_top_mm: 18,
            margin_right_mm: 16,
            margin_bottom_mm: 18,
            margin_left_mm: 16,
        };

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let parsed = read_odt_bytes(&bytes).expect("read should succeed");

        assert_eq!(parsed.sections[0].page, document.sections[0].page);
    }

    #[test]
    fn page_regions_and_fields_round_trip_through_styles_xml() {
        let mut document = Document::new_untitled();
        document.sections[0].page_regions.different_first_page = true;
        document.sections[0].page_regions.header.blocks =
            vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: vec![
                    Inline::text("Page "),
                    Inline::field(PageField::PageNumber),
                    Inline::text(" of "),
                    Inline::field(PageField::PageCount),
                ],
            })];
        document.sections[0].page_regions.footer.blocks =
            vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: vec![Inline::text("Updated "), Inline::field(PageField::Date)],
            })];

        let styles = render_styles_xml(&document);
        assert!(styles.contains("<style:master-page style:name=\"Standard\""));
        assert!(styles.contains(r#"<style:header-first word900:blank-region="true"><text:p/>"#));
        assert!(styles.contains(r#"<style:footer-first word900:blank-region="true"><text:p/>"#));

        let parsed =
            read_odt_bytes(&write_odt_bytes(&document).expect("write should succeed")).unwrap();

        assert!(parsed.sections[0].page_regions.different_first_page);
        let PageRegionBlock::Paragraph(header) = &parsed.sections[0].page_regions.header.blocks[0];
        assert_eq!(header.inlines[1].field, Some(PageField::PageNumber));
        assert_eq!(header.inlines[3].field, Some(PageField::PageCount));
        let PageRegionBlock::Paragraph(footer) = &parsed.sections[0].page_regions.footer.blocks[0];
        assert_eq!(footer.inlines[1].field, Some(PageField::Date));
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn hidden_character_style_omits_text_bookmarks_and_comments() {
        let content = r#"<office:document-content
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
          <office:body><office:text><text:p>Before <text:span text:style-name="HiddenWords">
            <text:bookmark text:name="private-bookmark"/>
            <office:annotation office:name="private"><text:p>Hidden comment</text:p></office:annotation>
            Hidden phrase<office:annotation-end office:name="private"/>
          </text:span>after <text:span text:style-name="Unrelated">visible.</text:span></text:p></office:text></office:body>
        </office:document-content>"#;
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:alias="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:fake="urn:other">
          <office:styles>
            <s:style s:name="HiddenWords" s:family="text"><s:text-properties alias:display="none"/></s:style>
            <s:style s:name="Unrelated" s:family="text"><s:text-properties fake:display="none"/></s:style>
          </office:styles>
        </office:document-styles>"#;
        let parsed =
            read_odt_bytes(&test_package_with_content_and_styles(content, styles)).unwrap();
        let [Block::Paragraph(paragraph)] = parsed.sections[0].blocks.as_slice() else {
            panic!("expected a paragraph");
        };
        assert_eq!(
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>(),
            "Before after visible."
        );
        assert!(paragraph.bookmark_id.is_none());
        assert!(parsed.comments.is_empty());
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(parsed.warnings[0].code, "odt_hidden_text_omitted");
        let xml = content_xml_from_package(&write_odt_bytes(&parsed).unwrap());
        assert!(!xml.contains("Hidden phrase") && !xml.contains("Hidden comment"));
    }

    #[test]
    fn hidden_revision_endpoint_does_not_mark_following_visible_text() {
        let xml = r#"<office:document-content
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:dc="http://purl.org/dc/elements/1.1/">
          <office:automatic-styles><style:style style:name="HiddenWords" style:family="text">
            <style:text-properties text:display="none"/>
          </style:style></office:automatic-styles>
          <office:body><office:text>
            <text:tracked-changes><text:changed-region text:id="ct1"><text:insertion><office:change-info>
              <dc:creator>Test reviewer</dc:creator><dc:date>2026-01-01</dc:date>
            </office:change-info></text:insertion></text:changed-region></text:tracked-changes>
            <text:p>Before <text:change-start text:change-id="ct1"/>visible text <text:span text:style-name="HiddenWords">hidden<text:change-end text:change-id="ct1"/></text:span>after.</text:p>
          </office:text></office:body>
        </office:document-content>"#;
        let parsed = read_odt_bytes(&test_package_with_content(xml)).unwrap();
        assert_eq!(
            parsed.sections[0].blocks,
            [paragraph_block("Before visible text after.")]
        );
        let mut warnings = parsed
            .warnings
            .iter()
            .map(|warning| warning.code.as_str())
            .collect::<Vec<_>>();
        warnings.sort_unstable();
        assert_eq!(
            warnings,
            ["odt_hidden_text_omitted", "odt_unsupported_tracked_change"]
        );
    }

    #[test]
    fn removing_hidden_spans_keeps_empty_paragraphs_and_explicit_breaks() {
        let mut source = Document::new_untitled();
        source.sections[0].blocks = vec![
            paragraph_block("Before"),
            Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: "body".into(),
                format: Default::default(),
                inlines: Vec::new(),
            }),
            Block::PageBreak,
            paragraph_block("After"),
        ];
        let content = render_content_xml(&source, &BTreeMap::new())
            .unwrap()
            .replace(
                "</office:automatic-styles>",
                r#"<style:style style:name="HiddenWords" style:family="text"><style:text-properties text:display="none"/></style:style></office:automatic-styles>"#,
            )
            .replace(
                r#"<text:p text:style-name="body"></text:p>"#,
                r#"<text:p text:style-name="body"><text:span text:style-name="HiddenWords">Not visible</text:span></text:p>"#,
            );
        assert!(content.contains("Not visible"));
        let package = test_package_with_content_and_styles(&content, &render_styles_xml(&source));
        let parsed = read_odt_bytes(&package).unwrap();
        assert_eq!(parsed.sections[0].blocks, source.sections[0].blocks);
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(parsed.warnings[0].code, "odt_hidden_text_omitted");
        let reopened = read_odt_bytes(&write_odt_bytes(&parsed).unwrap()).unwrap();
        assert_eq!(reopened.sections[0].blocks, source.sections[0].blocks);
        assert!(reopened.warnings.is_empty());
    }

    #[test]
    fn formatted_live_dates_use_fixed_odf_styles_and_round_trip() {
        let mut document = Document::new_untitled();
        document.meta.modified_at = "2026-03-09T12:00:00Z".parse().unwrap();
        let mut paragraph_style = document.styles[&StyleId::from("body")].clone();
        paragraph_style.id = StyleId::from("900w-date-iso");
        document
            .styles
            .insert(paragraph_style.id.clone(), paragraph_style);
        let fields = [
            (PageField::DateMdyShort, "900w-date-mdy-short", "3/9/26"),
            (PageField::DateMdy, "900w-date-mdy", "03/09/2026"),
            (PageField::DateDmy, "900w-date-dmy", "09/03/2026"),
            (PageField::DateIso, "900w-date-iso", "2026-03-09"),
        ];
        let mut inlines = vec![
            Inline::text("Current date "),
            Inline::field(PageField::Date),
        ];
        inlines.extend(fields.map(|(field, _, _)| {
            let mut inline = Inline::field(field);
            inline.marks = vec![InlineMark::Bold];
            inline
        }));
        let section = &mut document.sections[0];
        section.blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: "body".into(),
            format: Default::default(),
            inlines: inlines.clone(),
        })];
        let date_paragraph = PageRegionBlock::Paragraph(PageRegionParagraph {
            inlines: inlines.clone(),
        });
        section.page_regions.header.blocks = vec![date_paragraph.clone()];
        section.page_regions.footer.blocks = vec![date_paragraph];

        let bytes = write_odt_bytes(&document).unwrap();
        let content = content_xml_from_package(&bytes);
        let mut styles = String::new();
        ZipArchive::new(Cursor::new(&bytes))
            .unwrap()
            .by_name("styles.xml")
            .unwrap()
            .read_to_string(&mut styles)
            .unwrap();
        for xml in [&content, &styles] {
            assert!(xml.contains("<text:date>1970-01-01</text:date>"));
            for (_, name, cached) in fields {
                assert!(xml.contains(&format!(
                    r#"<number:date-style style:name="{name}" number:format-source="fixed" number:automatic-order="false">"#
                )));
                assert!(xml.contains(&format!(
                    r#"<text:date style:data-style-name="{name}" text:fixed="false">{cached}</text:date>"#
                )));
            }
            assert!(xml.contains(concat!(
                r#"<number:year number:style="long"/><number:text>-</number:text>"#,
                r#"<number:month number:style="long"/><number:text>-</number:text>"#,
                r#"<number:day number:style="long"/></number:date-style>"#,
            )));
        }

        let parsed = read_odt_bytes(&bytes).unwrap();
        assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
        assert_eq!(
            parsed.sections[0].page_regions,
            document.sections[0].page_regions
        );
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    const WRITER_ISO_DATE_STYLE: &str = concat!(
        r#"<number:date-style style:name="N49"><number:year number:style="long"/>"#,
        r#"<number:text>-</number:text><number:month number:style="long"/>"#,
        r#"<number:text>-</number:text><number:day number:style="long"/></number:date-style>"#,
    );

    fn writer_date_test_package(
        body_styles: &str,
        shared_common_styles: &str,
        shared_automatic_styles: &str,
        body: &str,
        region: &str,
    ) -> Vec<u8> {
        let namespaces = concat!(
            r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
            r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
            r#"xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" "#,
            r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0""#,
        );
        let content = format!(
            "<office:document-content {namespaces}>\
                <office:automatic-styles>{body_styles}</office:automatic-styles>\
                <office:body><office:text>{body}</office:text></office:body>\
             </office:document-content>"
        );
        let styles = format!(
            r#"<office:document-styles {namespaces}>
                <office:styles>{shared_common_styles}</office:styles>
                <office:automatic-styles>{shared_automatic_styles}</office:automatic-styles>
                <office:master-styles><style:master-page style:name="Standard">
                    <style:header>{region}</style:header><style:footer>{region}</style:footer>
                </style:master-page></office:master-styles>
            </office:document-styles>"#
        );
        test_package_with_content_and_styles(&content, &styles)
    }

    #[test]
    fn writer_renamed_live_date_styles_resolve_in_body_and_regions() {
        let short_mdy = concat!(
            r#"<n:date-style xmlns:n="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" "#,
            r#"style:name="N30" n:automatic-order="true" n:format-source="language">"#,
            "<n:month/><n:text>/</n:text><n:day/><n:text>/</n:text><n:year/></n:date-style>",
        );
        let long_mdy = concat!(
            r#"<number:date-style style:name="N36" number:automatic-order="true">"#,
            r#"<number:month number:style="long"/><number:text>/</number:text>"#,
            r#"<number:day number:style="long"/><number:text>/</number:text>"#,
            r#"<number:year number:style="long"/></number:date-style>"#,
        );
        let long_dmy = concat!(
            r#"<number:date-style style:name="N129">"#,
            r#"<number:day number:style="long"/><number:text>/</number:text>"#,
            r#"<number:month number:style="long"/><number:text>/</number:text>"#,
            r#"<number:year number:style="long"/></number:date-style>"#,
        );
        let fields = [
            ("N30", "3/9/26", PageField::DateMdyShort),
            ("N36", "03/09/2026", PageField::DateMdy),
            ("N129", "09/03/2026", PageField::DateDmy),
            ("N49", "2026-03-09", PageField::DateIso),
        ];
        let region = fields
            .iter()
            .map(|(name, cache, _)| {
                format!(
                    r#"<text:p><text:date style:data-style-name="{name}" text:date-value="2026-03-09T12:00:00">{cache}</text:date></text:p>"#
                )
            })
            .collect::<String>();
        let local = WRITER_ISO_DATE_STYLE.replace("N49", "N97");
        let body = format!(r#"{region}<text:p><text:date style:data-style-name="N97"/></text:p>"#);
        let parsed = read_odt_bytes(&writer_date_test_package(
            &local,
            long_dmy,
            &format!("{short_mdy}{long_mdy}{WRITER_ISO_DATE_STYLE}"),
            &body,
            &region,
        ))
        .unwrap();
        let section = &parsed.sections[0];
        let expected = fields.map(|(_, _, field)| Inline::field(field));
        assert_eq!(section.blocks.len(), expected.len() + 1);
        for (block, field) in section.blocks.iter().zip(
            expected
                .iter()
                .cloned()
                .chain([Inline::field(PageField::DateIso)]),
        ) {
            let Block::Paragraph(paragraph) = block else {
                panic!("expected a body paragraph");
            };
            assert_eq!(paragraph.inlines, [field]);
        }
        for region in [&section.page_regions.header, &section.page_regions.footer] {
            assert_eq!(
                region.blocks,
                expected
                    .iter()
                    .cloned()
                    .map(|field| PageRegionBlock::Paragraph(PageRegionParagraph {
                        inlines: vec![field],
                    }))
                    .collect::<Vec<_>>(),
            );
        }
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let native = read_odt_bytes(&write_odt_bytes(&parsed).unwrap()).unwrap();
        assert_eq!(native.sections[0].blocks, section.blocks);
        assert_eq!(native.sections[0].page_regions, section.page_regions);
    }

    #[test]
    fn writer_date_style_rejects_conflicting_or_unsupported_definitions() {
        let live = r#"<text:p>Before <text:date style:data-style-name="N49">2026-03-09</text:date> after</text:p>"#;
        let duplicate =
            format!(r#"{WRITER_ISO_DATE_STYLE}<number:number-style style:name="N49"/>"#);
        let too_many = format!(
            "{WRITER_ISO_DATE_STYLE}{}",
            (1000..1000 + MAX_WRITER_DATE_STYLE_NAMES)
                .map(|id| format!(r#"<number:number-style style:name="N{id}"/>"#))
                .collect::<String>()
        );
        for definition in [
            String::new(),
            duplicate,
            too_many,
            WRITER_ISO_DATE_STYLE.replace(r#"style:name="N49""#, r#"style:name="N049""#),
            WRITER_ISO_DATE_STYLE.replace(
                r#"style:name="N49""#,
                r#"style:name="N49" number:language="en""#,
            ),
            WRITER_ISO_DATE_STYLE.replace(
                r#"style:name="N49""#,
                r#"style:name="N49" number:automatic-order="true""#,
            ),
            WRITER_ISO_DATE_STYLE
                .replace("number:month ", r#"number:month number:textual="true" "#),
            WRITER_ISO_DATE_STYLE
                .replace("number:year ", r#"number:year xmlns:number="urn:other" "#),
            WRITER_ISO_DATE_STYLE.replace(
                "<number:text>-",
                "<number:text><number:text/></number:text><number:text>-",
            ),
            WRITER_ISO_DATE_STYLE.replacen(r#"number:style="long""#, "", 1),
        ] {
            let parsed =
                read_odt_bytes(&writer_date_test_package("", "", &definition, live, live)).unwrap();
            let section = &parsed.sections[0];
            assert_eq!(
                section.blocks,
                [paragraph_block("Before 2026-03-09 after")],
                "{definition}"
            );
            for region in [&section.page_regions.header, &section.page_regions.footer] {
                assert_eq!(
                    region.blocks,
                    [PageRegionBlock::Paragraph(PageRegionParagraph {
                        inlines: vec![Inline::text("Before 2026-03-09 after")],
                    })],
                    "{definition}",
                );
            }
            assert!(parsed
                .warnings
                .iter()
                .any(|warning| warning.code == "odt_unsupported_date_style"));
        }

        let local_conflict = r#"<number:number-style style:name="N49"/>"#;
        let parsed = read_odt_bytes(&writer_date_test_package(
            local_conflict,
            "",
            WRITER_ISO_DATE_STYLE,
            live,
            live,
        ))
        .unwrap();
        assert_eq!(
            parsed.sections[0].blocks,
            [paragraph_block("Before 2026-03-09 after")]
        );
        let PageRegionBlock::Paragraph(header) = &parsed.sections[0].page_regions.header.blocks[0];
        assert_eq!(header.inlines[1].field, Some(PageField::DateIso));
    }

    #[test]
    fn writer_fixed_and_offset_dates_keep_cached_text() {
        let dates = concat!(
            r#"<text:p><text:date style:data-style-name="N49" text:fixed="1">2026-03-09</text:date> / "#,
            r#"<text:date style:data-style-name="N49" text:date-adjust="P1D">2026-03-10</text:date></text:p>"#,
        );
        let parsed = read_odt_bytes(&writer_date_test_package(
            "",
            "",
            WRITER_ISO_DATE_STYLE,
            dates,
            dates,
        ))
        .unwrap();
        assert_eq!(
            parsed.sections[0].blocks,
            [paragraph_block("2026-03-09 / 2026-03-10")]
        );
        let PageRegionBlock::Paragraph(footer) = &parsed.sections[0].page_regions.footer.blocks[0];
        assert_eq!(footer.inlines, [Inline::text("2026-03-09 / 2026-03-10")]);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn unsupported_date_styles_leave_cached_body_and_page_region_text() {
        let mut document = Document::new_untitled();
        document.meta.modified_at = "2026-03-09T12:00:00Z".parse().unwrap();
        let inlines = vec![
            Inline::text("Current date "),
            Inline::field(PageField::DateIso),
            Inline::text(" after date"),
        ];
        let section = &mut document.sections[0];
        section.blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: "body".into(),
            format: Default::default(),
            inlines: inlines.clone(),
        })];
        let region = PageRegionBlock::Paragraph(PageRegionParagraph { inlines });
        section.page_regions.header.blocks = vec![region.clone()];
        section.page_regions.footer.blocks = vec![region];

        let content = render_content_xml(&document, &BTreeMap::new()).unwrap();
        let styles = render_styles_xml(&document);
        let mut definition = String::new();
        render_date_style(&DATE_STYLES[3], &mut definition);
        let changed_width =
            definition.replacen("number:style=\"long\"", "number:style=\"short\"", 1);
        let duplicate = format!(
            r#"{definition}<number:text-style xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0" s:name="900w-date-iso"/>"#
        );
        let comment = format!("<!--{definition}-->");
        let cached = "Current date 2026-03-09 after date";
        for (original, replacement) in [
            (
                r#"style:data-style-name="900w-date-iso""#,
                r#"style:data-style-name="WriterDate""#,
            ),
            (definition.as_str(), ""),
            (definition.as_str(), changed_width.as_str()),
            (definition.as_str(), duplicate.as_str()),
            (definition.as_str(), comment.as_str()),
        ] {
            let package = test_package_with_content_and_styles(
                &content.replace(original, replacement),
                &styles.replace(original, replacement),
            );
            let parsed = read_odt_bytes(&package).unwrap();
            let section = &parsed.sections[0];
            assert_eq!(section.blocks, vec![paragraph_block(cached)]);
            for region in [&section.page_regions.header, &section.page_regions.footer] {
                assert_eq!(
                    region.blocks,
                    vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                        inlines: vec![Inline::text(cached)],
                    })]
                );
            }
            assert!(parsed
                .warnings
                .iter()
                .any(|warning| warning.code == "odt_unsupported_date_style"));
        }
    }

    #[test]
    fn unknown_empty_date_keeps_surrounding_text_and_legacy_dates() {
        let body = concat!(
            r#"<text:p xmlns:other="urn:oasis:names:tc:opendocument:xmlns:style:1.0">"#,
            r#"Before <text:date other:data-style-name="foreign"/>after<text:date>legacy</text:date></text:p>"#,
        );
        let parsed = read_odt_bytes(&test_package_with_text_body(body)).unwrap();
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(
            paragraph.inlines,
            vec![Inline::text("Before after"), Inline::field(PageField::Date)]
        );
    }

    #[test]
    fn fixed_dates_keep_their_text_even_with_a_native_date_style() {
        let body = concat!(
            r#"<text:p><text:date xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
            r#"style:data-style-name="900w-date-iso" text:fixed="true">2026-03-09</text:date></text:p>"#,
        );
        let package = test_package_with_text_body(body);
        let document = read_odt_bytes(&package).unwrap();
        assert_eq!(
            document.sections[0].blocks,
            vec![paragraph_block("2026-03-09")]
        );
    }

    #[test]
    fn disabled_page_regions_persist_without_external_rendering() {
        let mut document = Document::new_untitled();
        document.sections[0].page_regions.first_header.blocks =
            vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: vec![Inline::text("Saved inactive header")],
            })];
        document.sections[0].page_regions.even_footer.blocks =
            vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: vec![Inline::text("Saved inactive even footer")],
            })];
        let styles = render_styles_xml(&document);
        assert!(styles.contains("<word900:header-first><text:p>Saved inactive header</text:p>"));
        assert!(styles.contains("<word900:footer-left><text:p>Saved inactive even footer</text:p>"));
        assert!(!styles.contains("<style:header-first"));
        assert!(!styles.contains("<style:footer-left"));

        let bytes = write_odt_bytes(&document).expect("inactive region can be stored");
        let parsed = read_odt_bytes(&bytes).expect("inactive region can be reopened");
        assert_eq!(
            parsed.sections[0].page_regions,
            document.sections[0].page_regions
        );
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn native_first_and_even_regions_round_trip_with_an_active_empty_footer() {
        let mut document = Document::new_untitled();
        let regions = &mut document.sections[0].page_regions;
        regions.different_first_page = true;
        regions.different_even_pages = true;
        for (kind, label) in [
            (PageRegionKind::Header, "Regular header"),
            (PageRegionKind::Footer, "Regular footer"),
            (PageRegionKind::FirstHeader, "First header"),
            (PageRegionKind::FirstFooter, "First footer"),
            (PageRegionKind::EvenHeader, "Even header"),
        ] {
            regions.region_mut(kind).blocks =
                vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                    inlines: vec![Inline::text(label), Inline::field(PageField::PageNumber)],
                })];
        }

        let styles = render_styles_xml(&document);
        assert!(styles.contains(r#"word900:different-even-pages="true""#));
        assert!(styles.contains("<style:header-left><text:p>Even header<text:page-number>"));
        assert!(styles.contains(r#"<style:footer-left word900:blank-region="true"><text:p/>"#));
        let parsed = read_odt_bytes(&write_odt_bytes(&document).unwrap()).unwrap();
        assert_eq!(
            parsed.sections[0].page_regions,
            document.sections[0].page_regions
        );
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn legacy_native_missing_first_regions_stay_blank_on_reopen_and_save() {
        // 900Word 0.1.0 omitted empty first regions and recorded the setting.
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:word900="urn:900labs:900word:metadata">
            <office:master-styles>
              <style:master-page style:name="900w-master-page" word900:different-first-page="true">
                <style:header><text:p>Regular header</text:p></style:header>
                <style:footer><text:p>Regular footer</text:p></style:footer>
              </style:master-page>
            </office:master-styles></office:document-styles>"#;
        let content = render_content_xml(&Document::new_untitled(), &BTreeMap::new()).unwrap();
        let document = read_odt_bytes(&test_package_with_content_and_styles(&content, styles))
            .expect("legacy native package should open");
        let regions = &document.sections[0].page_regions;
        assert!(regions.different_first_page);
        assert!(regions.first_header.blocks.is_empty());
        assert!(regions.first_footer.blocks.is_empty());
        assert!(regions.header.has_content());
        assert!(regions.footer.has_content());
        assert!(document.warnings.is_empty());

        let reopened = read_odt_bytes(&write_odt_bytes(&document).unwrap()).unwrap();
        assert_eq!(&reopened.sections[0].page_regions, regions);
        assert!(reopened.warnings.is_empty());
    }

    #[test]
    fn writer_inactive_slots_share_regular_regions_and_active_empty_slots_stay_empty() {
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0">
            <office:master-styles><style:master-page style:name="Standard">
              <style:header><text:p>Regular header</text:p></style:header>
              <style:header-left style:display="false"/>
              <loext:header-first><text:p>First header</text:p></loext:header-first>
              <style:footer><text:p>Regular footer</text:p></style:footer>
              <style:footer-left style:display="1"><text:p text:style-name="Footer"/></style:footer-left>
            </style:master-page></office:master-styles></office:document-styles>"#;
        let parsed = parse_page_regions_xml(styles, DateStyleMatches::default()).unwrap();
        assert!(parsed.regions.different_first_page);
        assert!(parsed.regions.different_even_pages);
        assert_eq!(parsed.regions.first_footer, parsed.regions.footer);
        assert_eq!(parsed.regions.even_header, parsed.regions.header);
        assert!(parsed.regions.even_footer.blocks.is_empty());
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn foreign_hidden_slots_do_not_enable_page_overrides() {
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
            <office:master-styles><style:master-page style:name="Standard">
              <style:header style:display="0"><text:p>Hidden regular header</text:p></style:header>
              <style:header-left style:display="false"><text:p>Dormant even header</text:p></style:header-left>
              <style:footer-first style:display="false"/>
            </style:master-page></office:master-styles></office:document-styles>"#;
        let parsed = parse_page_regions_xml(styles, DateStyleMatches::default()).unwrap();
        assert!(!parsed.regions.different_first_page);
        assert!(!parsed.regions.different_even_pages);
        assert!(parsed.regions.header.blocks.is_empty());
        assert_eq!(
            parsed.regions.even_header.blocks,
            vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: vec![Inline::text("Dormant even header")],
            })]
        );
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn unsupported_display_values_keep_region_content_hidden() {
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0">
            <office:master-styles><style:master-page style:name="Standard">
              <style:header><text:p>Regular header</text:p></style:header>
              <style:header-first style:display="false"/>
              <style:footer s:display="unknown"><text:p>Hidden footer</text:p></style:footer>
              <style:footer-left s:display="unknown"><text:p>Hidden even footer</text:p></style:footer-left>
            </style:master-page></office:master-styles></office:document-styles>"#;
        let parsed = parse_page_regions_xml(styles, DateStyleMatches::default()).unwrap();
        assert!(parsed.regions.header.read_only);
        assert!(parsed.regions.first_header.read_only);
        assert!(parsed.regions.footer.read_only);
        assert!(parsed.regions.even_footer.read_only);
        assert!(parsed.regions.footer.blocks.is_empty());
        assert!(parsed.regions.even_footer.blocks.is_empty());
        assert!(!parsed.regions.different_even_pages);
        assert!(!parsed.regions.different_first_page);
        assert!(parsed
            .warnings
            .iter()
            .any(|w| w.code == "odt_header_footer_unsupported"));
    }

    #[test]
    fn writer_empty_regular_slots_resave_as_blank_carriers_without_phantom_lines() {
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
            <office:master-styles><style:master-page style:name="Standard">
              <style:header><text:p text:style-name="Header"/></style:header>
              <style:header-left><text:p>Even header</text:p></style:header-left>
            </style:master-page></office:master-styles></office:document-styles>"#;
        let parsed = parse_page_regions_xml(styles, DateStyleMatches::default()).unwrap();
        assert!(parsed.regions.different_even_pages);
        assert!(parsed.regions.header.blocks.is_empty());
        assert!(parsed.warnings.is_empty());

        let mut document = Document::new_untitled();
        document.sections[0].page_regions = parsed.regions;
        let saved_styles = render_styles_xml(&document);
        assert!(saved_styles.contains(r#"<style:header word900:blank-region="true"><text:p/>"#));
        assert!(!saved_styles.contains("<style:footer-left"));
        let reopened = read_odt_bytes(&write_odt_bytes(&document).unwrap()).unwrap();
        assert_eq!(
            reopened.sections[0].page_regions,
            document.sections[0].page_regions
        );
    }

    #[test]
    fn external_master_pages_are_never_combined() {
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
            <office:master-styles>
              <style:master-page style:name="Standard" style:next-style-name="Alternate">
                <style:header><text:p>First master</text:p></style:header>
              </style:master-page>
              <style:master-page style:name="Alternate">
                <style:header><text:p>Second master</text:p></style:header>
                <style:header-left><text:p>Second master even</text:p></style:header-left>
              </style:master-page>
            </office:master-styles></office:document-styles>"#;
        let parsed = parse_page_regions_xml(styles, DateStyleMatches::default()).unwrap();
        assert_eq!(
            parsed.regions.header.blocks,
            vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: vec![Inline::text("First master")],
            })]
        );
        assert!(parsed.regions.header.read_only);
        assert!(!parsed.regions.different_even_pages);
        assert!(parsed.regions.even_header.blocks.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|w| w.code == "odt_unsupported_master_pages"));

        let mut document = Document::new_untitled();
        document.sections[0].page_regions = parsed.regions;
        assert!(matches!(
            write_odt_bytes(&document),
            Err(OdtError::ReadOnlyPageRegion)
        ));
    }

    #[test]
    fn external_first_page_regions_enable_the_first_page_setting() {
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
            <office:master-styles><style:master-page style:name="Standard">
              <style:header><text:p>Regular header</text:p></style:header>
              <style:header-first><text:p>First header</text:p></style:header-first>
              <style:footer-first/>
            </style:master-page></office:master-styles></office:document-styles>"#;
        let parsed = parse_page_regions_xml(styles, DateStyleMatches::default())
            .expect("external regions are supported");
        assert!(parsed.regions.different_first_page);
        let PageRegionBlock::Paragraph(first) = &parsed.regions.first_header.blocks[0];
        assert_eq!(first.inlines, vec![Inline::text("First header")]);
        assert!(parsed.regions.first_footer.blocks.is_empty());
    }

    #[test]
    fn unsupported_external_header_imports_read_only_and_refuses_rewrite() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text><text:p>Body</text:p></office:text></office:body>
            </office:document-content>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-styles
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
              xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
              office:version="1.3">
              <office:master-styles>
                <style:master-page>
                  <style:header>
                    <text:p>Visible header</text:p>
                    <table:table><table:table-row><table:table-cell><text:p>Complex</text:p></table:table-cell></table:table-row></table:table>
                  </style:header>
                </style:master-page>
              </office:master-styles>
            </office:document-styles>"#;

        let parsed =
            read_odt_bytes(&test_package_with_content_and_styles(content, styles)).unwrap();

        assert!(parsed.sections[0].page_regions.header.read_only);
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_header_footer_unsupported"));
        assert!(matches!(
            write_odt_bytes(&parsed),
            Err(OdtError::ReadOnlyPageRegion)
        ));
    }

    #[test]
    fn externally_styled_header_span_imports_read_only_and_refuses_rewrite() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text><text:p>Body</text:p></office:text></office:body>
            </office:document-content>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-styles
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
              office:version="1.3">
              <office:master-styles>
                <style:master-page>
                  <style:header>
                    <text:p><text:span text:style-name="ExternalHeaderStyle">Styled header</text:span></text:p>
                  </style:header>
                </style:master-page>
              </office:master-styles>
            </office:document-styles>"#;

        let parsed =
            read_odt_bytes(&test_package_with_content_and_styles(content, styles)).unwrap();

        assert!(parsed.sections[0].page_regions.header.read_only);
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_header_footer_unsupported"));
        assert!(matches!(
            write_odt_bytes(&parsed),
            Err(OdtError::ReadOnlyPageRegion)
        ));
    }

    #[test]
    fn paragraph_style_properties_round_trip_through_odt_styles() {
        let mut document = Document::new_untitled();
        document
            .register_style(Style {
                id: StyleId::from("quote"),
                name: "Quote".to_string(),
                kind: StyleKind::Paragraph,
                parent: None,
                properties: word_core::StyleProperties {
                    paragraph: Some(ParagraphFormat {
                        alignment: Some(ParagraphAlignment::Justify),
                        line_spacing_per_mille: Some(1500),
                        spacing_before_mm: Some(2),
                        spacing_after_mm: Some(5),
                        indent_start_mm: Some(8),
                        indent_end_mm: Some(3),
                        first_line_indent_mm: Some(-4),
                    }),
                    inline: None,
                    page: None,
                },
            })
            .expect("style should register");

        let parsed =
            read_odt_bytes(&write_odt_bytes(&document).expect("write should succeed")).unwrap();
        let style = parsed
            .style(&StyleId::from("quote"))
            .expect("quote style should import");
        let format = style
            .properties
            .paragraph
            .as_ref()
            .expect("paragraph style properties should import");

        assert_eq!(format.alignment, Some(ParagraphAlignment::Justify));
        assert_eq!(format.line_spacing_per_mille, Some(1500));
        assert_eq!(format.spacing_before_mm, Some(2));
        assert_eq!(format.spacing_after_mm, Some(5));
        assert_eq!(format.indent_start_mm, Some(8));
        assert_eq!(format.indent_end_mm, Some(3));
        assert_eq!(format.first_line_indent_mm, Some(-4));
    }

    #[test]
    fn writer_paragraph_style_lengths_round_to_native_millimetres() {
        let content = r#"<office:document-content
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
            <office:automatic-styles>
              <style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard">
                <style:paragraph-properties fo:margin-top="0.0783in" fo:margin-bottom="0.1181in"
                    fo:margin-left="0.8cm" fo:margin-right="3mm" fo:text-align="center" fo:line-height="115%"/>
              </style:style>
            </office:automatic-styles>
            <office:body><office:text><text:p text:style-name="P1">Centered text</text:p></office:text></office:body>
            </office:document-content>"#;
        let parsed = read_odt_bytes(&test_package_with_content(content)).unwrap();
        let style_id = StyleId::from("P1");
        let format = parsed
            .style(&style_id)
            .unwrap()
            .properties
            .paragraph
            .as_ref()
            .unwrap();
        assert_eq!(
            format,
            &ParagraphFormat {
                alignment: Some(ParagraphAlignment::Center),
                line_spacing_per_mille: Some(1150),
                spacing_before_mm: Some(2),
                spacing_after_mm: Some(3),
                indent_start_mm: Some(8),
                indent_end_mm: Some(3),
                ..ParagraphFormat::default()
            }
        );
        let bytes = write_odt_bytes(&parsed).unwrap();
        let native_xml = content_xml_from_package(&bytes);
        assert!(native_xml.contains(r#"fo:margin-top="2mm" fo:margin-bottom="3mm""#));
        let reopened = read_odt_bytes(&bytes).unwrap();
        assert_eq!(
            reopened
                .style(&style_id)
                .unwrap()
                .properties
                .paragraph
                .as_ref(),
            Some(format)
        );
        for value in ["9999in", "-1cm", "1e2mm", "10%"] {
            assert_eq!(parse_paragraph_mm_attr(value), None);
        }
    }

    #[test]
    fn authoring_formatting_round_trips_through_generated_odt_styles() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: StyleId::from("quote"),
                format: ParagraphFormat {
                    alignment: Some(ParagraphAlignment::Justify),
                    line_spacing_per_mille: Some(1500),
                    spacing_before_mm: Some(2),
                    spacing_after_mm: Some(5),
                    indent_start_mm: Some(8),
                    indent_end_mm: None,
                    first_line_indent_mm: Some(-4),
                },
                inlines: vec![Inline {
                    text: "Formatted text".to_string(),
                    marks: vec![InlineMark::Bold],
                    link: None,
                    comment_ids: Vec::new(),
                    style: InlineStyle {
                        font_family: Some("serif".to_string()),
                        font_size_pt: Some(14),
                        text_color: Some("#1f2937".to_string()),
                        highlight_color: Some("#fff3bf".to_string()),
                    },
                    field: None,
                    note_reference: None,
                    tracked_change: None,
                }],
            }),
            Block::List(ListBlock {
                definition_id: "900w-ordered".to_string(),
                items: vec![ListItem {
                    level: 3,
                    blocks: vec![Block::Paragraph(Paragraph {
                        bookmark_id: None,
                        style: StyleId::from("body"),
                        format: Default::default(),
                        inlines: vec![Inline::text("Nested item")],
                    })],
                }],
            }),
        ];

        let parsed =
            read_odt_bytes(&write_odt_bytes(&document).expect("write should succeed")).unwrap();

        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        assert_eq!(paragraph.style.as_str(), "quote");
        assert_eq!(
            paragraph.format.alignment,
            Some(ParagraphAlignment::Justify)
        );
        assert_eq!(paragraph.format.line_spacing_per_mille, Some(1500));
        assert_eq!(paragraph.format.first_line_indent_mm, Some(-4));
        assert_eq!(paragraph.inlines[0].marks, vec![InlineMark::Bold]);
        assert_eq!(
            paragraph.inlines[0].style.font_family.as_deref(),
            Some("serif")
        );
        assert_eq!(paragraph.inlines[0].style.font_size_pt, Some(14));
        assert_eq!(
            paragraph.inlines[0].style.text_color.as_deref(),
            Some("#1f2937")
        );
        assert_eq!(
            paragraph.inlines[0].style.highlight_color.as_deref(),
            Some("#fff3bf")
        );

        let Block::List(list) = &parsed.sections[0].blocks[1] else {
            panic!("second block should be a list");
        };
        assert_eq!(list.items[0].level, 3);
    }

    #[test]
    fn comments_round_trip_through_odt_annotations_with_formatting() {
        let created_at = "2026-06-25T12:00:00.123456789+00:00"
            .parse::<Timestamp>()
            .unwrap();
        let mut document = Document::new_untitled();
        document.comments.insert(
            "cmt-review".to_string(),
            CommentThread {
                id: "cmt-review".to_string(),
                author: "Local User".to_string(),
                body: "Check this wording.".to_string(),
                created_at,
                updated_at: created_at,
                resolved: true,
            },
        );
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![
                Inline::text("Before "),
                Inline {
                    text: "linked bold".to_string(),
                    marks: vec![InlineMark::Bold],
                    link: Some("https://example.invalid/review".to_string()),
                    comment_ids: vec!["cmt-review".to_string()],
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: None,
                },
                Inline::text(" after"),
            ],
        })];

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let content_xml = content_xml_from_package(&bytes);
        assert!(content_xml.contains("<office:annotation "));
        assert!(content_xml.contains("word900:comment-id=\"cmt-review\""));
        assert!(content_xml.contains("word900:resolved=\"true\""));
        assert!(content_xml.contains("<dc:creator>Local User</dc:creator>"));
        assert!(content_xml.contains("<dc:date>2026-06-25T12:00:00.123456789+00:00</dc:date>"));
        assert!(content_xml.contains("<text:p>Check this wording.</text:p>"));
        assert!(content_xml.contains("<office:annotation-end office:name=\"cmt-review\"/>"));

        let parsed = read_odt_bytes(&bytes).expect("read should succeed");
        let comment = parsed
            .comments
            .get("cmt-review")
            .expect("comment metadata should parse");
        assert_eq!(comment.author, "Local User");
        assert_eq!(comment.body, "Check this wording.");
        assert!(comment.resolved);
        assert_eq!(comment.created_at, created_at);

        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        let commented = paragraph
            .inlines
            .iter()
            .find(|inline| inline.text == "linked bold")
            .expect("commented inline should parse");
        assert_eq!(commented.marks, vec![InlineMark::Bold]);
        assert_eq!(
            commented.link.as_deref(),
            Some("https://example.invalid/review")
        );
        assert_eq!(commented.comment_ids, vec!["cmt-review"]);
    }

    #[test]
    fn notes_round_trip_through_odt_note_elements() {
        let mut document = Document::new_untitled();
        document.notes.insert(
            "note-source".to_string(),
            Note {
                id: "note-source".to_string(),
                kind: NoteKind::Footnote,
                body: "Source body".to_string(),
            },
        );
        document.notes.insert(
            "note-appendix".to_string(),
            Note {
                id: "note-appendix".to_string(),
                kind: NoteKind::Endnote,
                body: "Appendix body".to_string(),
            },
        );
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![
                Inline::text("Claim"),
                Inline::note_reference(InlineNoteReference {
                    id: "note-source".to_string(),
                    kind: NoteKind::Footnote,
                    label: "1".to_string(),
                }),
                Inline::text(" appendix"),
                Inline::note_reference(InlineNoteReference {
                    id: "note-appendix".to_string(),
                    kind: NoteKind::Endnote,
                    label: "i".to_string(),
                }),
            ],
        })];

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let content_xml = content_xml_from_package(&bytes);
        assert!(content_xml.contains("<text:note "));
        assert!(content_xml.contains("text:note-class=\"footnote\""));
        assert!(content_xml.contains("text:note-class=\"endnote\""));
        assert!(content_xml.contains("word900:note-id=\"note-source\""));
        assert!(content_xml.contains("word900:note-id=\"note-appendix\""));
        assert!(content_xml.contains("<text:note-citation>1</text:note-citation>"));
        assert!(content_xml.contains("<text:note-citation text:label=\"i\">i</text:note-citation>"));
        assert!(content_xml.contains("<text:p>Source body</text:p>"));
        assert!(content_xml.contains("<text:p>Appendix body</text:p>"));

        let parsed = read_odt_bytes(&bytes).expect("read should succeed");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.notes["note-source"].body, "Source body");
        assert_eq!(parsed.notes["note-appendix"].body, "Appendix body");
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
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
        assert_eq!(
            paragraph.inlines[3].note_reference,
            Some(InlineNoteReference {
                id: "note-appendix".to_string(),
                kind: NoteKind::Endnote,
                label: "i".to_string(),
            })
        );
    }

    #[test]
    fn writer_footnotes_and_endnotes_preserve_editable_anchors_and_body_text() {
        let body = concat!(
            r#"<text:p>Before <text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name="Footnote">Footnote body</text:p></text:note-body></text:note>"#,
            r#" between <text:note text:id="ftn2" text:note-class="endnote"><text:note-citation text:label="i">i</text:note-citation><text:note-body><text:p text:style-name="Endnote">First<text:line-break/> second<text:s text:c="2"/>segment<text:tab/>tab</text:p><text:p>Last paragraph</text:p></text:note-body></text:note> after</text:p>"#,
        );
        let mut parsed =
            read_odt_bytes(&test_package_with_text_body(body)).expect("package parses");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.notes.len(), 2);
        assert_eq!(parsed.notes["note-writer-ftn1"].body, "Footnote body");
        assert_eq!(
            parsed.notes["note-writer-ftn2"].body,
            "First\n second  segment\ttab\nLast paragraph",
        );
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("block should be a paragraph");
        };
        assert_eq!(paragraph.inlines[0], Inline::text("Before "));
        assert_eq!(paragraph.inlines[2], Inline::text(" between "));
        assert_eq!(paragraph.inlines[4], Inline::text(" after"));
        for (index, id, label, kind) in [
            (1, "note-writer-ftn1", "1", NoteKind::Footnote),
            (3, "note-writer-ftn2", "i", NoteKind::Endnote),
        ] {
            assert_eq!(
                paragraph.inlines[index].note_reference,
                Some(InlineNoteReference {
                    id: id.to_string(),
                    kind,
                    label: label.to_string(),
                })
            );
            assert_eq!(parsed.notes[id].kind, kind);
        }
        parsed
            .apply_command(word_core::DocumentCommand::UpdateNote {
                id: "note-writer-ftn1".to_string(),
                body: "Edited footnote body".to_string(),
            })
            .expect("Writer note is editable");
        let saved = write_odt_bytes(&parsed).expect("native resave");
        let reopened = read_odt_bytes(&saved).expect("native reopen");
        assert!(reopened.warnings.is_empty());
        assert_eq!(reopened.notes, parsed.notes);
        assert_eq!(reopened.sections[0].blocks, parsed.sections[0].blocks);
    }

    #[test]
    fn writer_notes_reserve_native_ids_and_reject_duplicate_source_ids() {
        let body = concat!(
            r#"<text:p><text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>Writer body</text:p></text:note-body></text:note>"#,
            r#"<text:note text:id="note-writer-ftn1" text:note-class="footnote" word900:note-id="note-writer-ftn1" word900:note-kind="footnote"><text:note-citation>2</text:note-citation><text:note-body><text:p>Native body</text:p></text:note-body></text:note>"#,
            r#"<text:note text:id="ftn1" text:note-class="endnote"><text:note-citation>3</text:note-citation><text:note-body><text:p>Duplicate</text:p></text:note-body></text:note></text:p>"#,
        );
        let parsed = read_odt_bytes(&test_package_with_text_body(body)).unwrap();
        assert_eq!(parsed.notes.len(), 2);
        assert_eq!(parsed.notes["note-writer-ftn1"].body, "Native body");
        assert_eq!(parsed.notes["note-writer-ftn1-2"].body, "Writer body");
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(
            paragraph.inlines[0].note_reference.as_ref().unwrap().id,
            "note-writer-ftn1-2"
        );
        assert_eq!(
            paragraph.inlines[1].note_reference.as_ref().unwrap().id,
            "note-writer-ftn1"
        );
        assert_eq!(paragraph.inlines[2], Inline::text("[endnote 3: Duplicate]"));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_duplicate_note"));
    }

    #[test]
    fn unsupported_writer_note_structure_omits_hidden_content_and_keeps_adjacent_text() {
        let body = concat!(
            r#"<text:p>Before <text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body>"#,
            r#"<text:p>Visible<text:hidden-text text:is-hidden="true"> secret inline</text:hidden-text>.</text:p>"#,
            r#"<text:p>secret before<text:span text:style-name="T1"><text:hidden-paragraph text:is-hidden="true"/></text:span>secret after</text:p>"#,
            r#"<text:section text:display="none"><text:p>secret section</text:p></text:section>"#,
            r#"<text:p>Still visible<office:annotation><text:p>private annotation</text:p></office:annotation>.</text:p>"#,
            r#"</text:note-body></text:note> After</text:p>"#,
        );
        let parsed = read_odt_bytes(&test_package_with_text_body(body)).unwrap();
        assert!(parsed.notes.is_empty());
        assert!(parsed.comments.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_note_content"));
        assert_eq!(
            parsed.sections[0].blocks,
            vec![paragraph_block(
                "Before [footnote 1: Visible.\nStill visible.] After"
            )]
        );
    }

    #[test]
    fn oversized_writer_space_run_preserves_bounded_visible_note_fallback() {
        let body = concat!(
            r#"<text:p>A<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation>"#,
            r#"<text:note-body><text:p>Body<text:s text:c="9999999999999999999999999999999999999999"/>Skipped</text:p></text:note-body></text:note>Z</text:p>"#,
        );
        let parsed = read_odt_bytes(&test_package_with_text_body(body)).unwrap();
        assert!(parsed.notes.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_invalid_note"));
        assert_eq!(
            parsed.sections[0].blocks,
            vec![paragraph_block("A[footnote 1: Body]Z")]
        );
    }

    #[test]
    fn non_word900_notes_with_safe_looking_ids_degrade_to_visible_text() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text>
                <text:p>Claim<text:note text:id="note-smuggle" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>External body</text:p></text:note-body></text:note></text:p>
              </office:text></office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert!(parsed.notes.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_note"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("block should be a paragraph");
        };
        let text = paragraph
            .inlines
            .iter()
            .map(|inline| inline.text.as_str())
            .collect::<String>();
        assert!(text.contains("Claim[footnote 1: External body]"));
    }

    #[test]
    fn word900_notes_without_odf_kind_degrade_to_visible_text() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:word900="https://900labs.example/ns/word"
              office:version="1.3">
              <office:body><office:text>
                <text:p>Claim<text:note text:id="note-missing-kind" word900:note-id="note-missing-kind" word900:note-kind="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>External body</text:p></text:note-body></text:note></text:p>
              </office:text></office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert!(parsed.notes.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_note"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("block should be a paragraph");
        };
        let text = paragraph
            .inlines
            .iter()
            .map(|inline| inline.text.as_str())
            .collect::<String>();
        assert!(text.contains("Claim[footnote 1: External body]"));
    }

    #[test]
    fn oversized_word900_note_degrades_to_visible_text_with_warning() {
        let oversized_body = "x".repeat(word_core::MAX_NOTE_BODY_CHARS + 1);
        let content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:word900="https://900labs.example/ns/word"
              office:version="1.3">
              <office:body><office:text>
                <text:p>Claim<text:note text:id="note-overflow" text:note-class="footnote" word900:note-id="note-overflow" word900:note-kind="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>{oversized_body}</text:p></text:note-body></text:note></text:p>
              </office:text></office:body>
            </office:document-content>"#
        );

        let parsed = read_odt_bytes(&test_package_with_content(&content)).expect("package parses");

        assert!(parsed.notes.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_invalid_note"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("block should be a paragraph");
        };
        let text = paragraph
            .inlines
            .iter()
            .map(|inline| inline.text.as_str())
            .collect::<String>();
        assert!(text.starts_with("Claim[footnote 1: "));
    }

    #[test]
    fn excess_word900_notes_degrade_to_visible_text_with_warning() {
        let mut notes = String::new();
        for index in 0..=word_core::MAX_NOTES {
            notes.push_str(&format!(
                r#"<text:note text:id="note-{index}" text:note-class="footnote" word900:note-id="note-{index}" word900:note-kind="footnote"><text:note-citation>{}</text:note-citation><text:note-body><text:p>Body {index}</text:p></text:note-body></text:note>"#,
                index + 1
            ));
        }
        let content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:word900="https://900labs.example/ns/word"
              office:version="1.3">
              <office:body><office:text>
                <text:p>Claim{notes}</text:p>
              </office:text></office:body>
            </office:document-content>"#
        );

        let parsed = read_odt_bytes(&test_package_with_content(&content)).expect("package parses");

        assert_eq!(parsed.notes.len(), word_core::MAX_NOTES);
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_too_many_notes"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("block should be a paragraph");
        };
        let text = paragraph
            .inlines
            .iter()
            .map(|inline| inline.text.as_str())
            .collect::<String>();
        assert!(text.contains("[footnote 513: Body 512]"));
    }

    #[test]
    fn tracked_changes_round_trip_as_odf_revisions_and_resolve_as_groups() {
        let created_at = "2026-06-25T12:00:00Z".parse::<Timestamp>().unwrap();
        let mut document = Document::new_untitled();
        document.track_changes.recording = true;
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![
                Inline::text("Before "),
                Inline {
                    text: "inserted".to_string(),
                    marks: vec![InlineMark::Underline],
                    link: Some("https://example.invalid/change".to_string()),
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(TrackedChange {
                        id: "chg-insert".to_string(),
                        kind: TrackedChangeKind::Insertion,
                        author: "Local User".to_string(),
                        created_at,
                    }),
                },
                Inline {
                    tracked_change: Some(TrackedChange {
                        id: "chg-insert".to_string(),
                        kind: TrackedChangeKind::Insertion,
                        author: "Local User".to_string(),
                        created_at,
                    }),
                    ..Inline::text(" together")
                },
                Inline {
                    text: " deleted".to_string(),
                    marks: vec![InlineMark::Strikethrough],
                    link: None,
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(TrackedChange {
                        id: "chg-delete".to_string(),
                        kind: TrackedChangeKind::Deletion,
                        author: "Local User".to_string(),
                        created_at,
                    }),
                },
            ],
        })];

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let content_xml = content_xml_from_package(&bytes);
        assert!(content_xml.contains("<text:tracked-changes text:track-changes=\"true\">"));
        assert!(content_xml.contains("word900:change-id=\"chg-insert\""));
        assert!(content_xml.contains("word900:change-id=\"chg-delete\""));
        assert!(content_xml.contains("<text:insertion><office:change-info>"));
        assert!(content_xml.contains("<text:deletion><office:change-info>"));
        assert!(content_xml.contains("<dc:creator>Local User</dc:creator>"));
        assert_eq!(content_xml.matches("<text:change-start ").count(), 1);
        assert_eq!(content_xml.matches("<text:change-end ").count(), 1);
        let (_, active_body) = content_xml.split_once("</text:tracked-changes>").unwrap();
        assert_eq!(active_body.matches("<text:change ").count(), 1);
        assert!(!active_body.contains("deleted"));

        let parsed = read_odt_bytes(&bytes).expect("read should succeed");
        assert!(parsed.track_changes.recording);
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        let inserted = paragraph
            .inlines
            .iter()
            .find(|inline| inline.text == "inserted")
            .expect("inserted inline should parse");
        let inserted_change = inserted
            .tracked_change
            .as_ref()
            .expect("inserted change metadata should parse");
        assert_eq!(inserted_change.kind, TrackedChangeKind::Insertion);
        assert_eq!(inserted_change.author, "Local User");
        assert_eq!(inserted_change.created_at, created_at);
        assert_eq!(
            inserted.link.as_deref(),
            Some("https://example.invalid/change")
        );
        assert_eq!(inserted.marks, vec![InlineMark::Underline]);

        let deleted = paragraph
            .inlines
            .iter()
            .find(|inline| inline.text == " deleted")
            .expect("deleted inline should parse");
        assert_eq!(
            deleted.tracked_change.as_ref().map(|change| change.kind),
            Some(TrackedChangeKind::Deletion)
        );
        assert_eq!(deleted.marks, vec![InlineMark::Strikethrough]);
        let together = paragraph
            .inlines
            .iter()
            .find(|inline| inline.text == " together")
            .unwrap();
        assert_eq!(together.tracked_change.as_ref(), Some(inserted_change));
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let resolved_text = |command| {
            let mut document = parsed.clone();
            document.apply_command(command).unwrap();
            let saved = read_odt_bytes(&write_odt_bytes(&document).unwrap()).unwrap();
            let [Block::Paragraph(paragraph)] = saved.sections[0].blocks.as_slice() else {
                panic!("expected the revised paragraph");
            };
            assert!(paragraph
                .inlines
                .iter()
                .all(|inline| inline.tracked_change.is_none()));
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>()
        };
        assert_eq!(
            resolved_text(word_core::DocumentCommand::AcceptAllTrackedChanges),
            "Before inserted together"
        );
        assert_eq!(
            resolved_text(word_core::DocumentCommand::RejectAllTrackedChanges),
            "Before  deleted"
        );
    }

    #[test]
    fn ambiguous_standard_revisions_keep_body_text_and_omit_deleted_payload_and_metadata() {
        let info = concat!(
            r#"<office:change-info xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
            "<dc:creator>Private review metadata</dc:creator><dc:date>2026-03-09T12:15:00</dc:date>",
            "</office:change-info>",
        );
        let deletion = format!(
            r#"<text:changed-region text:id="ct1"><text:deletion>{info}<text:p>Private deleted text</text:p></text:deletion></text:changed-region>"#
        );
        let rich = deletion.replace("Private deleted text", r#"<text:section text:display="none"><text:p>Private deleted text</text:p></text:section>"#);
        let insertion = |id| {
            format!(
                r#"<text:changed-region text:id="{id}"><text:insertion>{info}</text:insertion></text:changed-region>"#
            )
        };
        let duplicate_point = r#"<text:p>Visible<text:change text:change-id="ct1"/><text:change text:change-id="ct1"/></text:p>"#;
        let hidden_point = r#"<text:section text:display="none"><text:p><text:change text:change-id="ct1"/>Private hidden text</text:p></text:section><text:p>Visible</text:p>"#;
        for (changes, body) in [
            (deletion.clone(), r#"<text:p>Visible</text:p>"#),
            (deletion.clone(), duplicate_point),
            (deletion.clone(), hidden_point),
            (
                format!("{deletion}{deletion}"),
                r#"<text:p>Visible<text:change text:change-id="ct1"/></text:p>"#,
            ),
            (
                rich,
                r#"<text:p>Visible<text:change text:change-id="ct1"/></text:p>"#,
            ),
            (
                format!("{}{}", insertion("ct1"), insertion("ct2")),
                r#"<text:p><text:change-start text:change-id="ct1"/>Vis<text:change-start text:change-id="ct2"/>i<text:change-end text:change-id="ct1"/>ble<text:change-end text:change-id="ct2"/></text:p>"#,
            ),
        ] {
            let package = test_package_with_text_body(&format!(
                "<text:tracked-changes>{changes}</text:tracked-changes>{body}"
            ));
            let doc = read_odt_bytes(&package).unwrap();
            assert!(doc.track_changes.recording);
            assert!(doc
                .warnings
                .iter()
                .any(|warning| warning.code == "odt_unsupported_tracked_change"));
            let [Block::Paragraph(paragraph)] = doc.sections[0].blocks.as_slice() else {
                panic!("expected the visible paragraph");
            };
            assert_eq!(
                paragraph
                    .inlines
                    .iter()
                    .map(|inline| inline.text.as_str())
                    .collect::<String>(),
                "Visible"
            );
            assert!(paragraph
                .inlines
                .iter()
                .all(|inline| inline.tracked_change.is_none()));
            assert!(!content_xml_from_package(&write_odt_bytes(&doc).unwrap()).contains("Private"));
        }
    }

    #[test]
    fn legacy_fallback_keeps_tracked_fields() {
        let mut document = Document::new_untitled();
        let Block::Paragraph(paragraph) = &mut document.sections[0].blocks[0] else {
            panic!("expected a paragraph")
        };
        let mut field = Inline::field(PageField::Date);
        field.tracked_change = Some(TrackedChange::new(TrackedChangeKind::Deletion));
        paragraph.inlines.push(field);
        let bytes = write_odt_bytes(&document).unwrap();
        let xml = content_xml_from_package(&bytes);
        assert!(xml.contains(r#"word900:change-kind="deletion""#));
        assert!(!xml.contains("<text:tracked-changes"));
        let parsed = read_odt_bytes(&bytes).unwrap();
        assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
    }

    #[test]
    fn legacy_fallback_keeps_commented_revision_ids_styles_and_anchors() {
        let mut document = Document::new_untitled();
        document.track_changes.recording = true;
        let date = "2026-03-09T12:15:00Z".parse::<Timestamp>().unwrap();
        let Block::Paragraph(paragraph) = &mut document.sections[0].blocks[0] else {
            panic!("expected a paragraph")
        };
        for (name, kind) in [
            ("deletion", TrackedChangeKind::Deletion),
            ("insertion", TrackedChangeKind::Insertion),
        ] {
            let id = format!("cmt-{name}");
            document.comments.insert(
                id.clone(),
                CommentThread {
                    id: id.clone(),
                    author: "Reviewer".to_owned(),
                    body: format!("{name} review"),
                    created_at: date,
                    updated_at: date,
                    resolved: false,
                },
            );
            let mut inline = Inline::text(format!("Revised {name}"));
            inline.comment_ids.push(id);
            inline.marks.push(InlineMark::Bold);
            inline.style.text_color = Some("#1d4ed8".to_owned());
            inline.tracked_change = Some(TrackedChange {
                id: format!("chg-{name}"),
                kind,
                author: "Reviser".to_owned(),
                created_at: date,
            });
            paragraph.inlines.push(inline);
        }
        let bytes = write_odt_bytes(&document).unwrap();
        let xml = content_xml_from_package(&bytes);
        assert!(!xml.contains("<text:tracked-changes"));
        assert!(xml.contains("word900:track-changes-recording=\"true\""));
        let parsed = read_odt_bytes(&bytes).unwrap();
        assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
        assert_eq!(parsed.comments, document.comments);
        assert!(parsed.track_changes.recording);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn native_odt_exceeding_standard_revision_limit_keeps_every_change() {
        let mut document = Document::new_untitled();
        let Block::Paragraph(paragraph) = &mut document.sections[0].blocks[0] else {
            panic!("expected a paragraph")
        };
        let date = "2026-03-09T12:15:00Z".parse::<Timestamp>().unwrap();
        for index in 0..513 {
            let mut inline = Inline::text(format!("Revision {index}"));
            inline.tracked_change = Some(TrackedChange {
                id: format!("chg-group-{index}"),
                kind: if index % 2 == 0 {
                    TrackedChangeKind::Deletion
                } else {
                    TrackedChangeKind::Insertion
                },
                author: "Reviser".to_owned(),
                created_at: date,
            });
            paragraph.inlines.push(inline);
        }
        let written = write_odt_bytes(&document).unwrap();
        let xml = content_xml_from_package(&written);
        assert!(!xml.contains("<text:tracked-changes"));
        assert_eq!(xml.matches("word900:change-id=").count(), 513);
        let parsed = read_odt_bytes(&written).unwrap();
        assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn body_revision_spans_leave_adjacent_plain_text_untracked() {
        let package = test_package_with_text_body(concat!(
            r#"<text:p><text:span word900:change-id="chg-insert" word900:change-kind="insertion" "#,
            r#"word900:change-created-at="2026-01-01T00:00:00Z">Inserted</text:span> "#,
            r#"<text:span word900:change-id="chg-delete" word900:change-kind="deletion" "#,
            r#"word900:change-created-at="2026-01-01T00:00:00Z">deleted</text:span> suffix</text:p>"#,
        ));
        let parsed = read_odt_bytes(&package).expect("body parses");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("expected a paragraph");
        };
        let runs = paragraph
            .inlines
            .iter()
            .map(|inline| {
                (
                    inline.text.as_str(),
                    inline.tracked_change.as_ref().map(|change| change.kind),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            runs,
            [
                ("Inserted", Some(TrackedChangeKind::Insertion)),
                (" ", None),
                ("deleted", Some(TrackedChangeKind::Deletion)),
                (" suffix", None),
            ]
        );
    }

    #[test]
    fn recorded_paragraph_paste_boundaries_and_group_survive_native_odt() {
        use word_core::{DocumentCommand, ParagraphBreakSide};

        let insertion = TrackedChange {
            id: "chg-paragraph-paste".to_owned(),
            kind: TrackedChangeKind::Insertion,
            author: "Test \"reviser\" & editor".to_owned(),
            created_at: "2026-03-09T12:15:00Z".parse().unwrap(),
        };
        let deletion = TrackedChange {
            id: "chg-paragraph-replaced".to_owned(),
            kind: TrackedChangeKind::Deletion,
            ..insertion.clone()
        };
        let inserted = |text| Inline {
            tracked_change: Some(insertion.clone()),
            ..Inline::text(text)
        };
        let first = Inline {
            marks: vec![InlineMark::Bold],
            ..inserted("first")
        };
        let split =
            |ordinal, side| Inline::tracked_paragraph_break(insertion.clone(), ordinal, side);
        let paragraph = |inlines| {
            Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: "body".into(),
                format: Default::default(),
                inlines,
            })
        };
        let original = vec![
            paragraph(vec![Inline::text("Before the original text after.")]),
            paragraph(vec![Inline::text("Untouched paragraph.")]),
        ];
        let mut document = Document::new_untitled();
        document.track_changes.recording = true;
        document.sections[0].blocks = vec![
            paragraph(vec![
                Inline::text("Before "),
                Inline {
                    tracked_change: Some(deletion),
                    ..Inline::text("the original text")
                },
                first.clone(),
                split(1, ParagraphBreakSide::After),
            ]),
            paragraph(vec![
                split(1, ParagraphBreakSide::Before),
                split(2, ParagraphBreakSide::After),
            ]),
            paragraph(vec![
                split(2, ParagraphBreakSide::Before),
                inserted("second"),
                Inline::text(" after."),
            ]),
            original[1].clone(),
        ];
        let bytes = write_odt_bytes(&document).unwrap();
        let xml = content_xml_from_package(&bytes);
        assert_eq!(xml.matches("word900:paragraph-break-before=").count(), 2);
        assert_eq!(xml.matches("word900:paragraph-break-after=").count(), 2);
        assert!(!xml.contains("<text:tracked-changes"));
        assert!(!xml.contains(r#"word900:change-kind="paragraph-break""#));

        let reopened = read_odt_bytes(&bytes).unwrap();
        assert!(reopened.track_changes.recording);
        assert_eq!(reopened.sections[0].blocks, document.sections[0].blocks);
        assert!(reopened.warnings.is_empty(), "{:?}", reopened.warnings);
        let mut rejected = reopened.clone();
        rejected
            .apply_command(DocumentCommand::RejectAllTrackedChanges)
            .unwrap();
        let reopened_rejected = read_odt_bytes(&write_odt_bytes(&rejected).unwrap()).unwrap();
        assert_eq!(reopened_rejected.sections[0].blocks, original);
        let mut accepted = reopened;
        accepted
            .apply_command(DocumentCommand::AcceptAllTrackedChanges)
            .unwrap();
        let reopened_accepted = read_odt_bytes(&write_odt_bytes(&accepted).unwrap()).unwrap();
        assert_eq!(
            reopened_accepted.sections[0].blocks,
            [
                paragraph(vec![
                    Inline::text("Before "),
                    Inline {
                        tracked_change: None,
                        ..first
                    }
                ]),
                paragraph(Vec::new()),
                paragraph(vec![Inline::text("second after.")]),
                original[1].clone(),
            ]
        );
    }

    #[test]
    fn odt_keeps_paired_breaks_after_a_later_paragraph_format_or_bookmark_edit() {
        use word_core::{DocumentCommand, ParagraphBreakSide};

        let mut document = Document::new_untitled();
        let change = TrackedChange {
            id: "chg-formatted".to_owned(),
            kind: TrackedChangeKind::Insertion,
            author: "Test Editor".to_owned(),
            created_at: "2026-03-09T12:15:00Z".parse().unwrap(),
        };
        document.sections[0].blocks = vec![
            Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: "body".into(),
                format: Default::default(),
                inlines: vec![
                    Inline::text("Left"),
                    Inline::tracked_paragraph_break(change.clone(), 0, ParagraphBreakSide::After),
                ],
            }),
            Block::Paragraph(Paragraph {
                bookmark_id: Some("new-bookmark".to_owned()),
                style: "body".into(),
                format: ParagraphFormat {
                    alignment: Some(ParagraphAlignment::Center),
                    ..Default::default()
                },
                inlines: vec![
                    Inline::tracked_paragraph_break(change.clone(), 0, ParagraphBreakSide::Before),
                    Inline::text("Right"),
                ],
            }),
        ];
        let saved = write_odt_bytes(&document).unwrap();
        let mut reopened = read_odt_bytes(&saved).unwrap();
        assert_eq!(reopened.sections[0].blocks, document.sections[0].blocks);
        assert!(reopened.warnings.is_empty(), "{:?}", reopened.warnings);
        assert!(reopened
            .apply_command(DocumentCommand::RejectTrackedChange {
                id: change.id.clone()
            })
            .is_err());
        assert_eq!(reopened.sections[0].blocks, document.sections[0].blocks);
        reopened
            .apply_command(DocumentCommand::AcceptTrackedChange { id: change.id })
            .unwrap();
        let Block::Paragraph(right) = &reopened.sections[0].blocks[1] else {
            panic!("expected the right paragraph")
        };
        assert_eq!(right.bookmark_id.as_deref(), Some("new-bookmark"));
        assert_eq!(right.format.alignment, Some(ParagraphAlignment::Center));
        assert_eq!(right.inlines, [Inline::text("Right")]);
    }

    #[test]
    fn malformed_native_paragraph_boundary_metadata_does_not_join_visible_text() {
        use word_core::{DocumentCommand, ParagraphBreakSide};

        let make_attr = |side, author| {
            let change = TrackedChange {
                id: "chg-copy".to_owned(),
                kind: TrackedChangeKind::ParagraphBreak { ordinal: 1, side },
                author,
                created_at: "2026-03-09T12:15:00Z".parse().unwrap(),
            };
            escape_xml_attribute(&serde_json::to_string(&change).unwrap())
        };
        let before = make_attr(ParagraphBreakSide::Before, "Test Editor".to_owned());
        let after = make_attr(ParagraphBreakSide::After, "Test Editor".to_owned());
        let mismatched = make_attr(ParagraphBreakSide::Before, "Private metadata".to_owned());
        let cases = [
            format!(r#"<text:p word900:paragraph-break-after="{after}">Left</text:p><text:p>Right</text:p>"#),
            format!(r#"<text:p word900:paragraph-break-after="{after}">Left</text:p><text:p word900:paragraph-break-before="{mismatched}">Right</text:p>"#),
            format!(r#"<text:p word900:paragraph-break-after="{before}">Left</text:p><text:p word900:paragraph-break-before="{before}">Right</text:p>"#),
            format!(r#"<text:p word900:paragraph-break-after="{after}">Left</text:p><text:section><text:p word900:paragraph-break-before="{before}">Right</text:p></text:section>"#),
            format!(r#"<text:p word900:paragraph-break-after="{after}">Left</text:p><text:p word900:paragraph-break-before="{before}">Right</text:p>"#).repeat(2),
        ];
        for body in cases {
            let mut parsed = read_odt_bytes(&test_package_with_text_body(&body)).unwrap();
            assert!(parsed
                .warnings
                .iter()
                .any(|warning| warning.code == "odt_unsupported_tracked_change"));
            for block in &parsed.sections[0].blocks {
                let Block::Paragraph(paragraph) = block else {
                    panic!("expected visible paragraphs")
                };
                assert!(paragraph
                    .inlines
                    .iter()
                    .all(|inline| inline.tracked_change.is_none()));
            }
            let visible = parsed.sections[0].blocks.clone();
            parsed
                .apply_command(DocumentCommand::RejectAllTrackedChanges)
                .unwrap();
            assert_eq!(parsed.sections[0].blocks, visible);
            assert!(
                !content_xml_from_package(&write_odt_bytes(&parsed).unwrap())
                    .contains("Private metadata")
            );
        }
    }

    #[test]
    fn foreign_cross_paragraph_revision_keeps_visible_paragraphs_and_warns() {
        let body = concat!(
            r#"<text:tracked-changes text:track-changes="false"><text:changed-region text:id="ct1"><text:insertion>"#,
            r#"<office:change-info xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator>Test Writer</dc:creator><dc:date>2026-03-09T12:15:00</dc:date></office:change-info>"#,
            r#"</text:insertion></text:changed-region></text:tracked-changes>"#,
            r#"<text:p>Before <text:change-start text:change-id="ct1"/>first</text:p>"#,
            r#"<text:p/><text:p>second<text:change-end text:change-id="ct1"/> after.</text:p>"#,
        );
        let parsed = read_odt_bytes(&test_package_with_text_body(body)).unwrap();
        assert_eq!(
            parsed.sections[0].blocks,
            [
                paragraph_block("Before first"),
                Block::Paragraph(Paragraph {
                    style: "body".into(),
                    bookmark_id: None,
                    format: Default::default(),
                    inlines: Vec::new(),
                }),
                paragraph_block("second after."),
            ],
        );
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_tracked_change"));
    }

    #[test]
    fn non_word900_tracked_change_attributes_are_ignored() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:evil="urn:example:evil"
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body>
                <office:text evil:track-changes-recording="true">
                  <text:p>Before <text:span evil:change-id="chg-evil" evil:change-kind="deletion" evil:change-author="External User" evil:change-created-at="2026-06-25T12:00:00Z">keep</text:span></text:p>
                </office:text>
              </office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert!(!parsed.track_changes.recording);
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        assert!(paragraph
            .inlines
            .iter()
            .all(|inline| inline.tracked_change.is_none()));
    }

    #[test]
    fn malformed_word900_tracked_change_metadata_is_ignored() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:word900="urn:900labs:900word:metadata"
              office:version="1.3">
              <office:body>
                <office:text word900:track-changes-recording="true">
                  <text:p>Before <text:span word900:change-id="chg-bad" word900:change-kind="deletion" word900:change-created-at="not-a-date">keep</text:span></text:p>
                </office:text>
              </office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert!(parsed.track_changes.recording);
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsafe_tracked_change"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        assert!(paragraph
            .inlines
            .iter()
            .all(|inline| inline.tracked_change.is_none()));
    }

    #[test]
    fn unanchored_imported_comment_metadata_is_pruned() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:dc="http://purl.org/dc/elements/1.1/"
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:word900="urn:900word:metadata:1.0"
              office:version="1.3">
              <office:body><office:text><text:p>Before<office:annotation office:name="cmt-point" word900:comment-id="cmt-point" word900:resolved="false"><dc:creator>Local User</dc:creator><dc:date>2026-06-25T12:00:00Z</dc:date><text:p>Point-only note</text:p></office:annotation><office:annotation-end office:name="cmt-point"/>After</text:p></office:text></office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert!(parsed.comments.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unanchored_comment"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        assert_eq!(
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>(),
            "BeforeAfter"
        );
        assert!(paragraph
            .inlines
            .iter()
            .all(|inline| inline.comment_ids.is_empty()));
    }

    #[test]
    fn foreign_annotation_id_imports_comment_text() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:dc="http://purl.org/dc/elements/1.1/"
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text><text:p>Before<office:annotation office:name="annotation-1"><dc:creator>External User</dc:creator><dc:date>2026-06-25T12:00:00Z</dc:date><text:p>Foreign comment body</text:p></office:annotation>anchored<office:annotation-end office:name="annotation-1"/>After</text:p></office:text></office:body>
            </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert_eq!(parsed.comments.len(), 1);
        let comment = parsed
            .comments
            .values()
            .next()
            .expect("foreign comment should import");
        assert_eq!(comment.author, "External User");
        assert_eq!(comment.body, "Foreign comment body");
        assert!(!comment.resolved);
        assert!(validate_comment_id(&comment.id).is_ok());
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a paragraph");
        };
        let anchored = paragraph
            .inlines
            .iter()
            .find(|inline| inline.text == "anchored")
            .expect("anchored inline should parse");
        assert_eq!(anchored.comment_ids, vec![comment.id.clone()]);
    }

    #[test]
    fn foreign_comment_range_preserves_formatted_paragraphs_and_reserves_later_ids() {
        let package = test_package_with_text_body(
            r#"<text:p>Before<office:annotation office:name="foreign">
                <text:p><text:span text:style-name="Bold">Important</text:span><text:s text:c="2"/>review</text:p>
                <text:p>Second paragraph</text:p></office:annotation>first part</text:p>
                <text:p>second part<office:annotation-end office:name="foreign"/>after</text:p>
                <text:p><office:annotation office:name="native-range" word900:comment-id="cmt-import-1" word900:resolved="true">
                <text:p>Native comment</text:p></office:annotation>native target<office:annotation-end office:name="native-range"/></text:p>"#,
        );
        let parsed = read_odt_bytes(&package).expect("foreign comments parse");
        assert_eq!(parsed.comments.len(), 2);
        assert_eq!(parsed.comments["cmt-import-1"].body, "Native comment");
        assert!(parsed.comments["cmt-import-1"].resolved);
        assert_eq!(
            parsed.comments["cmt-import-2"].body,
            "Important  review\nSecond paragraph"
        );
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_comment_formatting_flattened"));
        let assert_anchors = |document: &Document| {
            let expected = vec![
                ("Before", vec![]),
                ("first part", vec!["cmt-import-2"]),
                ("second part", vec!["cmt-import-2"]),
                ("after", vec![]),
                ("native target", vec!["cmt-import-1"]),
            ];
            let actual: Vec<_> = document.sections[0]
                .blocks
                .iter()
                .flat_map(|block| {
                    let Block::Paragraph(paragraph) = block else {
                        panic!("expected a paragraph")
                    };
                    paragraph.inlines.iter().map(|inline| {
                        (
                            inline.text.as_str(),
                            inline
                                .comment_ids
                                .iter()
                                .map(String::as_str)
                                .collect::<Vec<_>>(),
                        )
                    })
                })
                .collect();
            assert_eq!(actual, expected);
        };
        assert_anchors(&parsed);
        let rewritten =
            write_odt_bytes(&parsed).expect("supported comments can be saved as a copy");
        let reopened = read_odt_bytes(&rewritten).expect("copy reopens");
        assert_eq!(reopened.comments, parsed.comments);
        assert_anchors(&reopened);
    }

    #[test]
    fn foreign_point_comment_is_reported_without_attaching_to_following_text() {
        let package = test_package_with_text_body(
            r#"<text:p>Before<office:annotation office:name="repeat"><text:p>Range</text:p></office:annotation>
            target<office:annotation-end office:name="repeat"/>after<office:annotation office:name="repeat">
            <text:p>Point at the paragraph end</text:p></office:annotation></text:p><text:p>Next</text:p>"#,
        );
        let parsed = read_odt_bytes(&package).expect("foreign point comment parses with warnings");
        assert_eq!(parsed.comments.len(), 1);
        assert_eq!(parsed.comments.values().next().unwrap().body, "Range");
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unanchored_comment"));
        let Block::Paragraph(next) = &parsed.sections[0].blocks[1] else {
            panic!("expected a paragraph")
        };
        assert_eq!(next.inlines, vec![Inline::text("Next")]);
    }

    #[test]
    fn bookmarks_and_internal_links_round_trip_through_odt() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::Heading(Heading {
                bookmark_id: Some("bm-heading".to_string()),
                level: 2,
                inlines: vec![Inline::text("Target")],
            }),
            Block::Paragraph(Paragraph {
                bookmark_id: Some("bm-body".to_string()),
                style: StyleId::from("body"),
                format: Default::default(),
                inlines: vec![Inline {
                    text: "Jump".to_string(),
                    marks: Vec::new(),
                    link: Some("#bm-heading".to_string()),
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: None,
                }],
            }),
        ];

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let content_xml = content_xml_from_package(&bytes);
        assert!(content_xml.contains(r#"<text:bookmark text:name="bm-heading"/>"#));
        assert!(content_xml.contains(r#"<text:bookmark text:name="bm-body"/>"#));
        let parsed = read_odt_bytes(&bytes).expect("read should succeed");

        let Block::Heading(heading) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a heading");
        };
        assert_eq!(heading.bookmark_id.as_deref(), Some("bm-heading"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[1] else {
            panic!("second block should be a paragraph");
        };
        assert_eq!(paragraph.bookmark_id.as_deref(), Some("bm-body"));
        assert_eq!(paragraph.inlines[0].link.as_deref(), Some("#bm-heading"));
    }

    #[test]
    fn heading_table_of_contents_round_trips_as_a_live_odf_index() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::TableOfContents(TableOfContents {
                title: "Contents".to_string(),
                entries: vec![
                    TableOfContentsEntry {
                        level: 1,
                        text: "Intro".to_string(),
                        target_bookmark_id: "bm-intro".to_string(),
                    },
                    TableOfContentsEntry {
                        level: 3,
                        text: "Details".to_string(),
                        target_bookmark_id: "bm-details".to_string(),
                    },
                ],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-intro".to_string()),
                level: 1,
                inlines: vec![Inline::text("Intro")],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-details".to_string()),
                level: 3,
                inlines: vec![Inline::text("Details")],
            }),
        ];

        let bytes = write_odt_bytes(&document).expect("write should succeed");
        let content_xml = content_xml_from_package(&bytes);
        assert!(content_xml.contains("<text:table-of-content text:name=\"Word900Contents\">"));
        assert!(content_xml.contains("<text:table-of-content-source"));
        assert!(content_xml.contains("xlink:href=\"#bm-intro\""));
        assert!(!content_xml.contains("<text:page-number"));
        assert!(!content_xml.contains("<text:page-count"));

        let parsed = read_odt_bytes(&bytes).expect("read should succeed");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let Block::TableOfContents(table_of_contents) = &parsed.sections[0].blocks[0] else {
            panic!("first block should remain a toc");
        };
        assert_eq!(table_of_contents.title, "Contents");
        assert_eq!(
            table_of_contents.entries,
            vec![
                TableOfContentsEntry {
                    level: 1,
                    text: "Intro".to_string(),
                    target_bookmark_id: "bm-intro".to_string(),
                },
                TableOfContentsEntry {
                    level: 3,
                    text: "Details".to_string(),
                    target_bookmark_id: "bm-details".to_string(),
                },
            ]
        );
    }

    #[test]
    fn explicit_manual_odf_index_preserves_custom_rows_and_links() {
        let mut document = Document::new_untitled();
        let toc = Block::TableOfContents(TableOfContents {
            title: "Reading order".to_string(),
            entries: vec![
                TableOfContentsEntry {
                    level: 1,
                    text: "Read this first".to_string(),
                    target_bookmark_id: "bm-end".to_string(),
                },
                TableOfContentsEntry {
                    level: 3,
                    text: "Background".to_string(),
                    target_bookmark_id: "bm-start".to_string(),
                },
            ],
        });
        document.sections[0].blocks = vec![
            toc.clone(),
            Block::Heading(Heading {
                bookmark_id: Some("bm-start".to_string()),
                level: 1,
                inlines: vec![Inline::text("Introduction")],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-omitted".to_string()),
                level: 1,
                inlines: vec![Inline::text("Omitted heading")],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-end".to_string()),
                level: 2,
                inlines: vec![Inline::text("Conclusion")],
            }),
        ];
        let bytes = write_odt_bytes(&document).unwrap();
        let xml = content_xml_from_package(&bytes);
        assert!(xml.contains(r#"<text:table-of-content text:name="Word900ManualContents">"#));
        let parsed = read_odt_bytes(&bytes).unwrap();
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.sections[0].blocks[0], toc);

        // An ordinary outline with the same custom cached rows must not be promoted.
        let generic = xml.replace("Word900ManualContents", "UnknownIndex");
        let parsed = read_odt_bytes(&test_package_with_content(&generic)).unwrap();
        let blocks = &parsed.sections[0].blocks;
        assert!(matches!(&blocks[0], Block::Paragraph(p) if p.inlines[0].text == "Reading order"));
        assert!(matches!(&blocks[1], Block::Paragraph(p)
            if p.inlines[0].text == "Read this first"
                && p.inlines[0].link.as_deref() == Some("#bm-end")));
        assert!(parsed
            .warnings
            .iter()
            .any(|w| w.code == "odt_unsupported_table_of_contents"));
    }

    #[test]
    fn writer_updated_index_resolves_explicit_heading_ranges_and_inherited_row_styles() {
        let headings = [
            ("bm-intro", "Introduction", 1, "__RefHeading___Toc10_22"),
            ("bm-detail", "Renamed detail", 2, "__RefHeading___Toc12_22"),
        ];
        let mut document = Document::new_untitled();
        let entries = headings
            .iter()
            .map(|&(id, text, level, _)| TableOfContentsEntry {
                level,
                text: text.to_owned(),
                target_bookmark_id: id.to_owned(),
            })
            .collect();
        let expected = Block::TableOfContents(TableOfContents {
            title: "Curated reading".to_owned(),
            entries,
        });
        let mut blocks = vec![expected.clone()];
        blocks.extend(headings.iter().map(|&(id, text, level, _)| {
            Block::Heading(Heading {
                bookmark_id: Some(id.to_owned()),
                level,
                inlines: vec![Inline::text(text)],
            })
        }));
        document.sections[0].blocks = blocks;

        let xml = content_xml_from_package(&write_odt_bytes(&document).unwrap());
        let mut refreshed = xml.replace("Word900Contents", "Word900ManualContents");
        let mut styles = String::new();
        for (index, (id, label, level, alias)) in headings.into_iter().enumerate() {
            let style = format!("P{level}");
            let parent = format!("Word900TOCLevel{level}");
            styles.push_str(&format!(
                r#"<style:style style:name="{style}" style:family="paragraph" style:parent-style-name="{parent}"><style:paragraph-properties><style:tab-stops/></style:paragraph-properties></style:style>"#
            ));
            refreshed = refreshed
                .replace(
                    &format!(r#"<text:p text:style-name="{parent}">"#),
                    &format!(r#"<text:p text:style-name="{style}">"#),
                )
                .replace(
                    &format!(r##"xlink:href="#{id}""##),
                    &format!(r##"xlink:href="#{alias}""##),
                );
            let point = format!(r#"<text:bookmark text:name="{id}"/>"#);
            let start = format!(r#"<text:bookmark-start text:name="{alias}"/>"#);
            let end = format!(r#"<text:bookmark-end text:name="{alias}"/>"#);
            let prefix = if index == 0 {
                format!("{point}{start}")
            } else {
                format!("{start}{point}")
            };
            refreshed = refreshed.replace(
                &format!("{point}{label}</text:h>"),
                &format!("{prefix}{label}{end}</text:h>"),
            );
        }
        refreshed = refreshed.replace(
            "<office:automatic-styles>",
            &format!("<office:automatic-styles>{styles}"),
        );

        let read = |xml: &str| read_odt_bytes(&test_package_with_content(xml)).unwrap();
        let parsed = read(&refreshed);
        assert_eq!(parsed.sections[0].blocks[0], expected);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let reopened = read_odt_bytes(&write_odt_bytes(&parsed).unwrap()).unwrap();
        assert_eq!(reopened.sections[0].blocks, parsed.sections[0].blocks);
        assert!(reopened.warnings.is_empty());

        for unsupported in [
            refreshed.replace(
                r#"<text:bookmark-end text:name="__RefHeading___Toc12_22"/>"#,
                "",
            ),
            refreshed.replace(
                r#"<text:bookmark-start text:name="__RefHeading___Toc10_22"/>"#,
                r#"<text:bookmark-start text:name="__RefHeading___Toc10_22"/><text:bookmark-start text:name="__RefHeading___Toc10_22"/>"#,
            ),
            refreshed.replace(
                r#"<text:bookmark-start text:name="__RefHeading___Toc12_22"/><text:bookmark text:name="bm-detail"/>"#,
                r#"<text:bookmark text:name="bm-detail"/>Outside the range <text:bookmark-start text:name="__RefHeading___Toc12_22"/>"#,
            ),
            refreshed.replace(
                "<style:tab-stops/>",
                r#"<style:tab-stops><style:tab-stop style:position="1cm"/></style:tab-stops>"#,
            ),
            refreshed.replace(
                r##"<text:a xlink:type="simple" xlink:href="#__RefHeading___Toc12_22">Renamed detail"##,
                r##"Renamed <text:a xlink:type="simple" xlink:href="#__RefHeading___Toc12_22">detail"##,
            ),
        ] {
            let parsed = read(&unsupported);
            assert!(matches!(&parsed.sections[0].blocks[0], Block::Paragraph(_)));
            assert!(parsed
                .warnings
                .iter()
                .any(|warning| warning.code == "odt_unsupported_table_of_contents"));
        }

        let stale = refreshed.replace(">Renamed detail</text:a>", ">Old detail</text:a>");
        let parsed = read(&stale);
        let Block::Paragraph(row) = &parsed.sections[0].blocks[2] else {
            panic!("stale index should retain its visible cached row");
        };
        assert_eq!(row.inlines[0].text, "Old detail");
        assert_eq!(row.inlines[0].link.as_deref(), Some("#bm-detail"));

        let incomplete = refreshed.replace(
            r#"<text:bookmark-end text:name="__RefHeading___Toc12_22"/>"#,
            "",
        );
        let parsed = read(&incomplete);
        let [Block::Paragraph(_), Block::Paragraph(valid), Block::Paragraph(unresolved), ..] =
            parsed.sections[0].blocks.as_slice()
        else {
            panic!("expected visible cached rows without promotion");
        };
        assert_eq!(valid.inlines[0].link.as_deref(), Some("#bm-intro"));
        assert_eq!(unresolved.inlines[0].link, None);
    }

    #[test]
    fn stale_custom_or_ambiguous_odf_indexes_keep_visible_paragraphs() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::TableOfContents(TableOfContents {
                title: "Project contents".to_string(),
                entries: vec![TableOfContentsEntry {
                    level: 1,
                    text: "Current heading".to_string(),
                    target_bookmark_id: "bm-heading".to_string(),
                }],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-heading".to_string()),
                level: 1,
                inlines: vec![Inline::text("Current heading")],
            }),
            paragraph_block("After index"),
        ];
        let xml = content_xml_from_package(&write_odt_bytes(&document).unwrap());
        for variant in [
            xml.replace("Current heading</text:h>", "Renamed heading</text:h>"),
            xml.replace(
                "<text:index-entry-text/>",
                "<text:index-entry-page-number/>",
            ),
            xml.replace(
                "After index",
                r#"<text:bookmark text:name="bm-heading"/>After index"#,
            ),
            xml.replace(r##"xlink:href="#bm-heading""##, r##"xlink:href="#absent""##),
        ] {
            let parsed = read_odt_bytes(&test_package_with_content(&variant)).unwrap();
            let blocks = &parsed.sections[0].blocks;
            assert!(
                matches!(&blocks[0], Block::Paragraph(p) if p.inlines[0].text == "Project contents")
            );
            assert!(
                matches!(&blocks[1], Block::Paragraph(p) if p.inlines[0].text == "Current heading")
            );
            assert!(matches!(blocks[2], Block::Heading(_)));
            assert!(
                matches!(&blocks[3], Block::Paragraph(p) if p.inlines[0].text == "After index")
            );
            assert!(parsed
                .warnings
                .iter()
                .any(|w| w.code == "odt_unsupported_table_of_contents"));
        }
        let hidden = xml.replace(
            r#"text:style-name="Word900TOCLevel1"><text:a"#,
            r#"text:style-name="Word900TOCLevel1" text:display="none"><text:a"#,
        );
        let parsed = read_odt_bytes(&test_package_with_content(&hidden)).unwrap();
        let blocks = &parsed.sections[0].blocks;
        assert_eq!(blocks.len(), 3);
        assert!(
            matches!(&blocks[0], Block::Paragraph(p) if p.inlines[0].text == "Project contents")
        );
        assert!(matches!(blocks[1], Block::Heading(_)));
        assert!(parsed
            .warnings
            .iter()
            .any(|w| w.code == "odt_unsupported_table_of_contents"));
    }

    #[test]
    fn table_cell_presentation_round_trips_through_word900_metadata() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Table(Table {
            column_widths: Vec::new(),
            rows: vec![TableRow {
                cells: vec![TableCell {
                    presentation: TableCellPresentation {
                        background_color: Some("#fff3bf".to_string()),
                        text_alignment: Some(ParagraphAlignment::Center),
                        border: TableCellBorder::Hidden,
                    },
                    blocks: vec![Block::Paragraph(Paragraph {
                        bookmark_id: None,
                        style: StyleId::from("body"),
                        format: Default::default(),
                        inlines: vec![Inline::text("Styled cell")],
                    })],
                }],
            }],
        })];

        let bytes = write_odt_bytes(&document).expect("odt should write");
        let content_xml = content_xml_from_package(&bytes);
        assert!(content_xml.contains("word900:cell-background-color=\"#fff3bf\""));
        assert!(content_xml.contains("word900:cell-text-align=\"center\""));
        assert!(content_xml.contains("word900:cell-border=\"hidden\""));

        let parsed = read_odt_bytes(&bytes).expect("odt should read");
        let Block::Table(table) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a table");
        };
        let presentation = &table.rows[0].cells[0].presentation;
        assert_eq!(presentation.background_color.as_deref(), Some("#fff3bf"));
        assert_eq!(
            presentation.text_alignment,
            Some(ParagraphAlignment::Center)
        );
        assert_eq!(presentation.border, TableCellBorder::Hidden);
    }

    #[test]
    fn table_column_widths_round_trip_through_word900_metadata() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Table(Table {
            column_widths: vec![250, 750],
            rows: vec![TableRow {
                cells: vec![
                    TableCell {
                        presentation: Default::default(),
                        blocks: vec![paragraph_block("Narrow")],
                    },
                    TableCell {
                        presentation: Default::default(),
                        blocks: vec![paragraph_block("Wide")],
                    },
                ],
            }],
        })];

        let bytes = write_odt_bytes(&document).expect("odt should write");
        let content_xml = content_xml_from_package(&bytes);
        assert!(content_xml.contains("word900:column-widths=\"250,750\""));
        assert!(content_xml.contains("<table:table-column table:style-name=\"900w-column-250\"/><table:table-column table:style-name=\"900w-column-750\"/><table:table-row>"));
        assert!(content_xml.contains("style:rel-column-width=\"250*\""));
        assert!(content_xml.contains("style:rel-column-width=\"750*\""));

        let parsed = read_odt_bytes(&bytes).expect("odt should read");
        let Block::Table(table) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a table");
        };
        assert_eq!(table.column_widths, vec![250, 750]);

        let legacy_xml = content_xml.replace(
            "<table:table-column table:style-name=\"900w-column-250\"/><table:table-column table:style-name=\"900w-column-750\"/>",
            "",
        );
        let legacy = read_odt_bytes(&test_package_with_content(&legacy_xml)).unwrap();
        assert_eq!(legacy.sections[0].blocks, parsed.sections[0].blocks);
    }

    #[test]
    fn writer_table_column_widths_reopen_repeated_relative_columns() {
        let content = column_width_test_content(
            r#"<style:style style:name="Table1" style:family="table">
                <style:table-properties table:align="margins"/>
               </style:style>
               <style:style style:name="Table1.A" style:family="table-column">
                <style:table-column-properties style:rel-column-width="16383*"/>
               </style:style>
               <style:style style:name="Table1.C" style:family="table-column">
                <style:table-column-properties style:rel-column-width="32769*"/>
               </style:style>"#,
            "",
            r#"<table:table-column table:style-name="Table1.A" table:number-columns-repeated="2"/>
               <table:table-column table:style-name="Table1.C"/>"#,
        );
        let parsed = read_odt_bytes(&test_package_with_content(&content)).unwrap();
        let Block::Table(table) = &parsed.sections[0].blocks[0] else {
            panic!("expected a table");
        };
        assert_eq!(table.column_widths, [250, 250, 500]);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let reopened = read_odt_bytes(&write_odt_bytes(&parsed).unwrap()).unwrap();
        assert_eq!(reopened.sections[0].blocks, parsed.sections[0].blocks);

        let custom_table_size = content.replace(
            r#"table:align="margins""#,
            r#"table:align="margins" style:width="100mm""#,
        );
        let parsed = read_odt_bytes(&test_package_with_content(&custom_table_size)).unwrap();
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.message.contains("'table-properties'")));
    }

    #[test]
    fn writer_table_column_widths_take_precedence_over_stale_private_values() {
        let content = column_width_test_content(
            r#"<style:style style:name="A" style:family="table-column">
                <style:table-column-properties style:column-width="2cm"/>
               </style:style>
               <style:style style:name="B" style:family="table-column">
                <style:table-column-properties style:column-width="35mm"/>
               </style:style>"#,
            r#"word900:column-widths="250,250,500""#,
            r#"<table:table-column table:style-name="A"/>
               <table:table-column table:style-name="B"/>
               <table:table-column table:style-name="C"/>"#,
        );
        let styles = r#"<office:document-styles
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0">
           <office:styles>
            <s:style s:name="A" s:family="table-column">
             <s:table-column-properties s:column-width="25mm"/>
            </s:style>
            <s:style s:name="C" s:family="table-column">
             <s:table-column-properties s:column-width="4.5cm"/>
            </s:style>
           </office:styles>
          </office:document-styles>"#;
        let parsed =
            read_odt_bytes(&test_package_with_content_and_styles(&content, styles)).unwrap();
        let Block::Table(table) = &parsed.sections[0].blocks[0] else {
            panic!("expected a table");
        };
        assert_eq!(table.column_widths, [200, 350, 450]);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn invalid_or_complex_writer_table_column_widths_fall_back_without_stale_widths() {
        const STYLES: &str = r#"
          <style:style style:name="A" style:family="table-column">
           <style:table-column-properties style:rel-column-width="1*"/>
          </style:style>
          <style:style style:name="B" style:family="table-column">
           <style:table-column-properties style:rel-column-width="2*"/>
          </style:style>"#;
        const DECLARATIONS: &str = r#"
          <table:table-column table:style-name="A" table:number-columns-repeated="2"/>
          <table:table-column table:style-name="B"/>"#;
        let content = column_width_test_content(
            STYLES,
            r#"word900:column-widths="250,250,500""#,
            DECLARATIONS,
        );
        for invalid in [
            content.replace("repeated=\"2\"", "repeated=\"90000000\""),
            content.replace("repeated=\"2\"", "repeated=\"1\""),
            content.replace("table:style-name=\"B\"", "table:style-name=\"Missing\""),
            content.replace(
                "style:rel-column-width=\"2*\"",
                "style:column-width=\"40mm\"",
            ),
            content.replace(
                "style:rel-column-width=\"2*\"",
                "style:rel-column-width=\"1*\" style:use-optimal-column-width=\"true\"",
            ),
            content.replace(
                "style:rel-column-width=\"2*\"",
                "style:rel-column-width=\"100*\"",
            ),
            content.replace(STYLES, &format!("{STYLES}{STYLES}")),
            content.replace(
                "<table:table-cell>",
                "<table:table-cell table:number-columns-spanned=\"2\">",
            ),
            content.replace(
                "<table:table-cell>",
                "<table:table-cell table:number-columns-repeated=\"2\">",
            ),
            content.replace(
                "<table:table-row>",
                "<table:table-row table:number-rows-repeated=\"2\">",
            ),
            content.replace(
                "<table:table-cell><text:p>C</text:p></table:table-cell>",
                "",
            ),
        ] {
            let parsed = read_odt_bytes(&test_package_with_content(&invalid)).unwrap();
            let Block::Table(table) = &parsed.sections[0].blocks[0] else {
                panic!("expected a table");
            };
            assert!(table.column_widths.is_empty(), "{invalid}");
            assert!(parsed
                .warnings
                .iter()
                .any(|warning| warning.code == "odt_table_column_formatting_flattened"));
        }
    }

    fn column_width_test_content(styles: &str, table_attributes: &str, columns: &str) -> String {
        format!(
            r#"<office:document-content
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:word900="urn:900labs:900word:metadata">
            <office:automatic-styles>{styles}</office:automatic-styles>
            <office:body><office:text><table:table {table_attributes}>
            {columns}<table:table-row>
             <table:table-cell><text:p>A</text:p></table:table-cell>
             <table:table-cell><text:p>B</text:p></table:table-cell>
             <table:table-cell><text:p>C</text:p></table:table-cell>
            </table:table-row></table:table></office:text></office:body>
            </office:document-content>"#
        )
    }

    #[test]
    fn invalid_external_table_column_width_metadata_is_ignored() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
          <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
              xmlns:word900="urn:900labs:900word:metadata">
            <office:body><office:text>
              <table:table word900:column-widths="10,990">
                <table:table-row>
                  <table:table-cell><text:p>A</text:p></table:table-cell>
                  <table:table-cell><text:p>B</text:p></table:table-cell>
                </table:table-row>
              </table:table>
            </office:text></office:body>
          </office:document-content>"#;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");
        let Block::Table(table) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a table");
        };
        assert!(table.column_widths.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_invalid_table_column_widths"));
    }

    #[test]
    fn table_cell_presentation_omits_unrecognized_background_color() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Table(Table {
            column_widths: Vec::new(),
            rows: vec![TableRow {
                cells: vec![TableCell {
                    presentation: TableCellPresentation {
                        background_color: Some("rgb(1, 2, 3)".to_string()),
                        text_alignment: None,
                        border: TableCellBorder::Visible,
                    },
                    blocks: vec![Block::Paragraph(Paragraph {
                        bookmark_id: None,
                        style: StyleId::from("body"),
                        format: Default::default(),
                        inlines: vec![Inline::text("Cell")],
                    })],
                }],
            }],
        })];

        let bytes = write_odt_bytes(&document).expect("odt should write");
        let content_xml = content_xml_from_package(&bytes);
        assert!(!content_xml.contains("cell-background-color"));
        assert!(!content_xml.contains("rgb(1"));
    }

    #[test]
    fn invalid_external_table_cell_presentation_attrs_are_ignored() {
        let content = r##"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:word900="urn:900labs:900word:metadata"
              office:version="1.3">
              <office:body><office:text>
                <table:table>
                  <table:table-row>
                    <table:table-cell
                      word900:cell-background-color="#ff00ff"
                      word900:cell-text-align="diagonal"
                      word900:cell-border="double">
                      <text:p>External cell</text:p>
                    </table:table-cell>
                  </table:table-row>
                </table:table>
              </office:text></office:body>
            </office:document-content>"##;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let Block::Table(table) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a table");
        };
        let presentation = &table.rows[0].cells[0].presentation;
        assert!(presentation.is_default());
        assert_eq!(presentation.background_color, None);
        assert_eq!(presentation.text_alignment, None);
        assert_eq!(presentation.border, TableCellBorder::Visible);
    }

    #[test]
    fn large_generated_table_of_contents_round_trips_within_model_limits() {
        for (case, entry_count, label) in [
            ("ASCII labels", 100, "A".repeat(130)),
            (
                "maximum Unicode labels",
                word_core::MAX_TABLE_OF_CONTENTS_ENTRIES,
                "🧪".repeat(word_core::MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS),
            ),
        ] {
            let entries = (0..entry_count)
                .map(|index| TableOfContentsEntry {
                    level: (index % 3 + 1) as u8,
                    text: label.clone(),
                    target_bookmark_id: format!("bm-{index:04}-{}", "x".repeat(56)),
                })
                .collect::<Vec<_>>();
            assert!(serde_json::to_string(&entries).unwrap().len() > 16 * 1024);
            let toc = TableOfContents::new(entries);
            let mut document = Document::new_untitled();
            document.sections[0].blocks = std::iter::once(Block::TableOfContents(toc.clone()))
                .chain(toc.entries.iter().map(|entry| {
                    Block::Heading(Heading {
                        bookmark_id: Some(entry.target_bookmark_id.clone()),
                        level: entry.level,
                        inlines: vec![Inline::text(&entry.text)],
                    })
                }))
                .collect();

            let bytes = write_odt_bytes(&document).expect("bounded TOC can be saved");
            let parsed = read_odt_bytes(&bytes).expect("bounded TOC document reopens");
            let Block::TableOfContents(reopened) = &parsed.sections[0].blocks[0] else {
                panic!("{case} should reopen as a contents block");
            };
            assert_eq!(reopened.entries.len(), entry_count, "{case}");
            assert!(reopened == &toc, "{case} changed on reopen");
            assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        }
    }

    #[test]
    fn mismatched_table_of_contents_metadata_imports_as_visible_text() {
        let hidden_entries =
            escape_xml(r#"[{"level":1,"text":"Hidden payload","target_bookmark_id":"bm-hidden"}]"#);
        let content = format!(
            r##"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:xlink="http://www.w3.org/1999/xlink"
              xmlns:word900="urn:900labs:900word:metadata"
              office:version="1.3">
              <office:body><office:text>
                <text:p text:style-name="900w-toc" word900:block-type="table-of-contents" word900:toc-title="Contents" word900:toc-entries="{hidden_entries}">
                  Contents<text:line-break/><text:a xlink:href="#bm-visible">Visible heading</text:a>
                </text:p>
              </office:text></office:body>
            </office:document-content>"##
        );

        let parsed = read_odt_bytes(&test_package_with_content(&content)).expect("package parses");

        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_toc_metadata"));
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
            panic!("mismatched toc should import as a paragraph");
        };
        let visible_text = paragraph
            .inlines
            .iter()
            .map(|inline| inline.text.as_str())
            .collect::<String>();
        assert!(visible_text.contains("Visible heading"));
        assert!(!visible_text.contains("Hidden payload"));
    }

    #[test]
    fn table_of_contents_metadata_requires_matching_visible_links_and_a_bounded_json_array() {
        let entry = TableOfContentsEntry {
            level: 1,
            text: "Visible heading".to_string(),
            target_bookmark_id: "bm-visible".to_string(),
        };
        let entries = serde_json::to_string(&[&entry]).unwrap();
        let malformed = format!("{},]", entries.trim_end_matches(']'));
        let excessive_count =
            serde_json::to_string(&vec![&entry; word_core::MAX_TABLE_OF_CONTENTS_ENTRIES + 1])
                .unwrap();
        assert!(excessive_count.len() < MAX_TOC_ENTRIES_JSON_BYTES);
        let oversized = format!("{}{entries}", " ".repeat(MAX_TOC_ENTRIES_JSON_BYTES));

        for (case, json, link, should_recognize) in [
            ("matching split link", entries.as_str(), "#bm-visible", true),
            ("wrong target", entries.as_str(), "#bm-different", false),
            ("trailing comma", malformed.as_str(), "#bm-visible", false),
            (
                "too many entries",
                excessive_count.as_str(),
                "#bm-visible",
                false,
            ),
            ("oversized JSON", oversized.as_str(), "#bm-visible", false),
        ] {
            let body = format!(
                r#"<text:p xmlns:xlink="http://www.w3.org/1999/xlink" text:style-name="900w-toc" word900:block-type="table-of-contents" word900:toc-title="Contents" word900:toc-entries="{}">Contents<text:line-break/><text:a xlink:href="{link}">Visible<text:span> heading</text:span></text:a></text:p>"#,
                escape_xml(json)
            );
            let parsed =
                read_odt_bytes(&test_package_with_text_body(&body)).expect("package parses");
            if should_recognize {
                assert!(parsed.warnings.is_empty(), "{case}");
                assert!(
                    matches!(
                        &parsed.sections[0].blocks[0],
                        Block::TableOfContents(toc) if toc.entries == [entry.clone()]
                    ),
                    "{case}"
                );
                continue;
            }
            assert!(
                parsed
                    .warnings
                    .iter()
                    .any(|warning| warning.code == "odt_unsupported_toc_metadata"),
                "{case}"
            );
            let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[0] else {
                panic!("{case} should import as a paragraph");
            };
            let visible_text = paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>();
            assert_eq!(visible_text, "Contents\nVisible heading", "{case}");
            assert!(
                paragraph
                    .inlines
                    .iter()
                    .any(|inline| inline.link.as_deref() == Some(link)),
                "{case}"
            );
        }
    }

    #[test]
    fn oversized_table_of_contents_metadata_imports_as_visible_text() {
        let oversized_entries = escape_xml(&format!(
            r#"[{{"level":1,"text":"{}","target_bookmark_id":"bm-visible"}}]"#,
            "A".repeat(17 * 1024)
        ));
        let content = format!(
            r##"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:xlink="http://www.w3.org/1999/xlink"
              xmlns:word900="urn:900labs:900word:metadata"
              office:version="1.3">
              <office:body><office:text>
                <text:p text:style-name="900w-toc" word900:block-type="table-of-contents" word900:toc-title="Contents" word900:toc-entries="{oversized_entries}">
                  Contents<text:line-break/><text:a xlink:href="#bm-visible">Visible heading</text:a>
                </text:p>
              </office:text></office:body>
            </office:document-content>"##
        );

        let parsed = read_odt_bytes(&test_package_with_content(&content)).expect("package parses");

        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_toc_metadata"));
        assert!(matches!(&parsed.sections[0].blocks[0], Block::Paragraph(_)));
    }

    #[test]
    fn unsafe_imported_bookmarks_and_internal_links_are_stripped() {
        let content = r##"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:xlink="http://www.w3.org/1999/xlink"
              office:version="1.3">
              <office:body><office:text>
                <text:h text:outline-level="1"><text:bookmark text:name="../bad"/><text:a xlink:href="#../bad">Unsafe</text:a></text:h>
                <text:p><text:bookmark text:name="bm-good"/><text:a xlink:href="#bm-good">Safe</text:a></text:p>
              </office:text></office:body>
            </office:document-content>"##;

        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        let Block::Heading(heading) = &parsed.sections[0].blocks[0] else {
            panic!("first block should be a heading");
        };
        assert_eq!(heading.bookmark_id, None);
        assert_eq!(heading.inlines[0].link, None);
        let Block::Paragraph(paragraph) = &parsed.sections[0].blocks[1] else {
            panic!("second block should be a paragraph");
        };
        assert_eq!(paragraph.bookmark_id.as_deref(), Some("bm-good"));
        assert_eq!(paragraph.inlines[0].link.as_deref(), Some("#bm-good"));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsafe_bookmark"));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsafe_link"));
    }

    #[test]
    fn parsed_documents_keep_default_list_definitions_for_new_lists() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              office:version="1.3">
              <office:body><office:text><text:p>Imported body</text:p></office:text></office:body>
            </office:document-content>"#;
        let mut document =
            read_odt_bytes(&test_package_with_content(content)).expect("package parses");
        document.sections[0].blocks.push(Block::List(ListBlock {
            definition_id: "900w-ordered".to_string(),
            items: vec![ListItem {
                level: 1,
                blocks: vec![Block::Paragraph(Paragraph {
                    bookmark_id: None,
                    style: StyleId::from("body"),
                    format: Default::default(),
                    inlines: vec![Inline::text("Numbered")],
                })],
            }],
        }));

        let parsed =
            read_odt_bytes(&write_odt_bytes(&document).expect("rewrite should succeed")).unwrap();

        let Block::List(list) = parsed.sections[0].blocks.last().expect("list should exist") else {
            panic!("last block should be a list");
        };
        assert_eq!(
            parsed
                .lists
                .get(&list.definition_id)
                .map(|definition| definition.ordered),
            Some(true)
        );
    }

    #[test]
    fn ordered_and_bullet_lists_use_standard_nested_items_and_reopen_flat() {
        let rows = [
            (1, "First"),
            (2, "Nested one"),
            (2, "Nested two"),
            (1, "Second"),
        ];
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            list_block(ORDERED_LIST_STYLE, &rows),
            list_block(UNORDERED_LIST_STYLE, &rows),
        ];

        let bytes = write_odt_bytes(&document).expect("lists should write");
        let xml = content_xml_from_package(&bytes);
        for level in 1..=MAX_LIST_LEVEL {
            assert!(xml.contains(&format!(
                r#"<text:list-level-style-number text:level="{level}""#
            )));
            assert!(xml.contains(&format!(
                r#"<text:list-level-style-bullet text:level="{level}""#
            )));
        }
        assert_eq!(
            xml.matches(r#"<text:list word900:list-continuation="true"><text:list-item>"#)
                .count(),
            2
        );
        assert!(!xml.contains("<text:list-item text:level="));

        let parsed = read_odt_bytes(&bytes).expect("lists should reopen");
        assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
        assert!(parsed.lists[ORDERED_LIST_STYLE].ordered);
        assert!(!parsed.lists[UNORDERED_LIST_STYLE].ordered);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn list_depth_jumps_keep_item_text_and_exact_bounded_levels() {
        let rows = [
            (4, "First at four"),
            (8, "Jump to eight"),
            (7, "To seven"),
            (2, "Back to two"),
            (0, "Below range"),
            (2, "Two"),
            (3, "Three"),
            (4, "Four"),
            (5, "Five"),
            (6, "Six"),
            (7, "Seven"),
            (8, "Eight"),
            (9, "Above range"),
            (1, "Last"),
        ];
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![list_block(ORDERED_LIST_STYLE, &rows)];
        let bytes = write_odt_bytes(&document).expect("list should write");
        let xml = content_xml_from_package(&bytes);
        assert_eq!(xml.matches("<text:list-item").count(), rows.len());
        assert!(xml.contains(r#"<text:list-item word900:list-level="4">"#));
        assert!(xml.contains(r#"<text:list-item word900:list-level="8">"#));
        assert!(xml.contains(r#"<text:list-item word900:list-level="7">"#));

        let rows = rows.map(|(level, text)| (level.clamp(1, MAX_LIST_LEVEL), text));
        let parsed = read_odt_bytes(&bytes).expect("list should reopen");
        assert_eq!(
            parsed.sections[0].blocks,
            [list_block(ORDERED_LIST_STYLE, &rows)]
        );
    }

    #[test]
    fn nested_list_blocks_keep_their_own_ordered_flag() {
        let mut document = Document::new_untitled();
        let Block::List(mut list) = list_block(
            ORDERED_LIST_STYLE,
            &[(1, "Root"), (2, "Continuation"), (1, "Last")],
        ) else {
            unreachable!("list fixture");
        };
        list.items[0].blocks.push(list_block(
            UNORDERED_LIST_STYLE,
            &[(1, "Bullet"), (2, "Nested bullet")],
        ));
        document.sections[0].blocks = vec![Block::List(list)];
        let bytes = write_odt_bytes(&document).expect("list should write");
        let parsed = read_odt_bytes(&bytes).expect("list should reopen");
        assert_eq!(parsed.sections[0].blocks, document.sections[0].blocks);
        assert!(parsed.lists[ORDERED_LIST_STYLE].ordered);
        assert!(!parsed.lists[UNORDERED_LIST_STYLE].ordered);
    }

    #[test]
    fn legacy_flat_levels_and_unmarked_nested_lists_keep_their_shape() {
        let content = r#"<office:document-content
          xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
          xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3">
          <office:body><office:text>
            <text:list text:style-name="900w-ordered">
              <text:list-item text:level="1"><text:p>One</text:p></text:list-item>
              <text:list-item text:level="2"><text:p>Two</text:p></text:list-item>
              <text:list-item text:level="8"><text:p>Eight</text:p></text:list-item>
            </text:list>
            <text:list text:style-name="external-ordered"><text:list-item>
              <text:p>Before</text:p>
              <text:list text:style-name="external-bullet"><text:list-item>
                <text:p>Child</text:p>
              </text:list-item></text:list>
              <text:p>After</text:p>
            </text:list-item></text:list>
          </office:text></office:body></office:document-content>"#;
        let parsed =
            read_odt_bytes(&test_package_with_content(content)).expect("list should import");
        let [legacy, Block::List(external)] = &parsed.sections[0].blocks[..] else {
            panic!("two lists expected");
        };
        assert_eq!(
            legacy,
            &list_block(ORDERED_LIST_STYLE, &[(1, "One"), (2, "Two"), (8, "Eight")])
        );
        assert_eq!(
            external.items[0].blocks,
            [
                paragraph_block("Before"),
                list_block("external-bullet", &[(1, "Child")]),
                paragraph_block("After"),
            ]
        );
    }

    #[test]
    fn marked_list_continuation_followed_by_text_does_not_reorder_it() {
        let content = r#"<office:document-content
          xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
          xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
          xmlns:word900="urn:900labs:900word:metadata" office:version="1.3">
          <office:body><office:text>
            <text:list text:style-name="900w-ordered" word900:flat-list="true"><text:list-item>
              <text:p>Before</text:p>
              <text:list word900:list-continuation="true"><text:list-item>
                <text:p>Child</text:p>
              </text:list-item></text:list>
              <text:p>After</text:p>
            </text:list-item></text:list>
          </office:text></office:body></office:document-content>"#;
        let parsed =
            read_odt_bytes(&test_package_with_content(content)).expect("list should import");
        let [Block::List(list)] = &parsed.sections[0].blocks[..] else {
            panic!("list expected");
        };
        assert_eq!(
            list.items[0].blocks,
            [
                paragraph_block("Before"),
                list_block(ORDERED_LIST_STYLE, &[(2, "Child")]),
                paragraph_block("After"),
            ]
        );
    }

    #[test]
    fn writer_decimal_lists_reopen_with_their_levels_and_independent_roots() {
        let body = r#"
          <text:list text:style-name="L1">
            <text:list-item><text:p>First</text:p><text:list>
              <text:list-item><text:p>Child one</text:p></text:list-item>
              <text:list-item><text:p>Child two</text:p><text:list>
                <text:list-item><text:p>Grandchild</text:p></text:list-item>
              </text:list></text:list-item>
            </text:list></text:list-item>
            <text:list-item><text:p>Second</text:p></text:list-item>
          </text:list>
          <text:list text:style-name="L1">
            <text:list-item><text:p>New list</text:p></text:list-item>
          </text:list>"#;
        let parsed = read_odt_bytes(&writer_decimal_test_package(body)).expect("Writer list");
        let expected = [
            (1, "First"),
            (2, "Child one"),
            (2, "Child two"),
            (3, "Grandchild"),
            (1, "Second"),
        ];
        assert_eq!(
            parsed.sections[0].blocks,
            [
                list_block("L1", &expected),
                list_block("L1", &[(1, "New list")]),
            ]
        );
        assert!(parsed.lists["L1"].ordered);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let bytes = write_odt_bytes(&parsed).expect("Writer list should save");
        let reopened = read_odt_bytes(&bytes).expect("native copy should reopen");
        assert_eq!(
            reopened.sections[0].blocks,
            [
                list_block(ORDERED_LIST_STYLE, &expected),
                list_block(ORDERED_LIST_STYLE, &[(1, "New list")]),
            ]
        );
    }

    #[test]
    fn writer_decimal_complex_list_items_keep_sublist_boundaries_and_block_order() {
        let body = r#"
          <text:list text:style-name="L1">
            <text:list-item><text:p>Before</text:p><text:list>
              <text:list-item><text:p>Child</text:p></text:list-item>
            </text:list><text:p>After</text:p></text:list-item>
          </text:list>
          <text:list text:style-name="L1">
            <text:list-item><text:p>Next</text:p><text:list text:style-name="L2">
              <text:list-item><text:p>Bullet</text:p></text:list-item>
            </text:list></text:list-item>
          </text:list>
          <text:list text:style-name="L1">
            <text:list-item><text:p>Root</text:p><text:list>
              <text:list-item text:start-value="5"><text:p>Restart</text:p></text:list-item>
            </text:list></text:list-item>
          </text:list>"#;
        let parsed = read_odt_bytes(&writer_decimal_test_package(body)).expect("Writer list");
        let [Block::List(with_trailing_text), Block::List(with_bullet), Block::List(with_restart)] =
            parsed.sections[0].blocks.as_slice()
        else {
            panic!("expected three top-level lists");
        };
        assert_eq!(with_trailing_text.items.len(), 1);
        assert_eq!(with_bullet.items.len(), 1);
        assert_eq!(with_restart.items.len(), 1);
        assert_eq!(
            with_trailing_text.items[0].blocks,
            [
                paragraph_block("Before"),
                list_block("L1", &[(1, "Child")]),
                paragraph_block("After"),
            ]
        );
        assert_eq!(
            with_bullet.items[0].blocks,
            [paragraph_block("Next"), list_block("L2", &[(1, "Bullet")])]
        );
        assert_eq!(
            with_restart.items[0].blocks,
            [paragraph_block("Root"), list_block("L1", &[(1, "Restart")])]
        );
        assert!(parsed.lists["L1"].ordered);
        assert!(!parsed.lists["L2"].ordered);
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsupported_list_numbering"));
    }

    fn writer_decimal_test_package(body: &str) -> Vec<u8> {
        let mut styles = String::new();
        for level in 1..=10 {
            styles.push_str(&format!(
                r#"<text:list-level-style-number text:level="{level}" loext:num-list-format="%{level}%." style:num-format="1" style:num-suffix="."/>"#
            ));
        }
        test_package_with_content(&format!(
            r#"<office:document-content
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0"
            office:version="1.3">
            <office:automatic-styles>
              <text:list-style style:name="L1">{styles}</text:list-style>
              <text:list-style style:name="L2">
                <text:list-level-style-bullet text:level="1" text:bullet-char="&#8226;"/>
              </text:list-style>
            </office:automatic-styles>
            <office:body><office:text>{body}</office:text></office:body>
          </office:document-content>"#
        ))
    }

    fn list_block(definition_id: &str, rows: &[(u8, &str)]) -> Block {
        Block::List(ListBlock {
            definition_id: definition_id.to_string(),
            items: rows
                .iter()
                .map(|&(level, text)| ListItem {
                    level,
                    blocks: vec![paragraph_block(text)],
                })
                .collect(),
        })
    }

    #[test]
    fn landscape_and_portrait_frames_use_scaled_extents_and_alignment() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks.clear();
        for (id, width, height, alignment, scale, caption) in [
            (
                "landscape.png",
                960_u32,
                540_u32,
                ImageAlignment::Right,
                200,
                "First\ncaption",
            ),
            (
                "portrait.png",
                480_u32,
                720_u32,
                ImageAlignment::Center,
                150,
                "Portrait caption",
            ),
        ] {
            // Only the image header is needed to exercise the dimension and package validation.
            let mut bytes = SAMPLE_PNG[..24].to_vec();
            bytes[16..20].copy_from_slice(&width.to_be_bytes());
            bytes[20..24].copy_from_slice(&height.to_be_bytes());
            document.assets.insert(
                id.to_owned(),
                AssetRef {
                    id: id.to_owned(),
                    byte_len: bytes.len(),
                    bytes,
                    media_type: "image/png".to_owned(),
                    original_name: None,
                },
            );
            document.sections[0].blocks.push(Block::Image(ImageBlock {
                asset_id: id.to_owned(),
                presentation: ImagePresentation {
                    alignment,
                    scale_percent: scale,
                    caption: Some(caption.to_owned()),
                },
                alt_text: Some(format!("Alt for {id}")),
            }));
        }

        let bytes = write_odt_bytes(&document).unwrap();
        let content = content_xml_from_package(&bytes);
        let styles = render_styles_xml(&document);
        for (role, name, width, height) in [
            (
                "Word900ImageCaptionRight",
                "right",
                "2.000000in",
                "1.125000in",
            ),
            (
                "Word900ImageCaptionCenter",
                "center",
                "1.000000in",
                "1.500000in",
            ),
        ] {
            assert!(styles.contains(&format!(
                r#"<style:style style:name="{role}" style:family="paragraph"><style:paragraph-properties fo:text-align="{name}"/>"#
            )));
            assert!(content.contains(&format!(r#"<text:p text:style-name="{role}""#)));
            assert!(content.contains(&format!(
                r#"text:anchor-type="as-char" svg:width="{width}" svg:height="{height}" word900:alignment="{name}""#
            )));
        }
        assert!(content.contains("</draw:frame><text:line-break/>First<text:line-break/>caption"));
        assert!(content.contains("<svg:desc>Alt for landscape.png</svg:desc>"));
        assert!(content.contains(r#"word900:caption="First&#10;caption""#));
        let parsed = read_odt_bytes(&bytes).unwrap();
        assert_eq!(parsed.sections[0].blocks.len(), 2);
        for (parsed_block, original_block) in parsed.sections[0]
            .blocks
            .iter()
            .zip(document.sections[0].blocks.iter())
        {
            let (Block::Image(parsed_image), Block::Image(original)) =
                (parsed_block, original_block)
            else {
                panic!("image and caption should reopen as one image block");
            };
            assert_eq!(parsed_image.presentation, original.presentation);
            assert_eq!(parsed_image.alt_text, original.alt_text);
            assert_eq!(
                parsed.assets[&parsed_image.asset_id].bytes,
                document.assets[&original.asset_id].bytes,
            );
        }
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn writer_image_roles_preserve_caption_alt_and_prose_order() {
        let frame = concat!(
            r#"<draw:frame draw:style-name="fr1" text:anchor-type="as-char" svg:width="1.25in" svg:height="1.25in">"#,
            r#"<draw:image xlink:href="Pictures/image.png"/><svg:desc>Harbor &amp; hills</svg:desc></draw:frame>"#,
        );
        let body = format!(
            r#"<text:p>Before</text:p>
               <text:p text:style-name="Word900ImageCaptionRight">{frame}<text:line-break/>Named caption</text:p>
               <text:p>After</text:p>
               <text:p text:style-name="Word900ImageCaptionRight">Prefix{frame}<text:line-break/>Suffix</text:p>
               <text:p text:style-name="Word900ImageCaptionRight">{frame}<text:line-break/><text:a xlink:href="https://example.invalid/">Linked prose</text:a></text:p>
               <text:p text:style-name="P2">{frame}<text:line-break/>Unmarked prose</text:p>"#
        );
        let parsed = read_odt_bytes(&writer_image_test_package(
            &body,
            "rect(0in, 0in, 0in, 0in)",
        ))
        .unwrap();
        let blocks = &parsed.sections[0].blocks;
        assert_eq!(blocks.len(), 10);
        for (index, expected) in [
            (0, "Before"),
            (2, "After"),
            (3, "Prefix"),
            (5, "\nSuffix"),
            (7, "\nLinked prose"),
            (9, "\nUnmarked prose"),
        ] {
            let Block::Paragraph(paragraph) = &blocks[index] else {
                panic!("paragraph missing at index {index}");
            };
            assert_eq!(
                paragraph
                    .inlines
                    .iter()
                    .map(|inline| inline.text.as_str())
                    .collect::<String>(),
                expected
            );
        }
        for index in [1, 4, 6, 8] {
            let Block::Image(image) = &blocks[index] else {
                panic!("image missing at index {index}");
            };
            assert_eq!(image.alt_text.as_deref(), Some("Harbor & hills"));
            assert_eq!(image.presentation.scale_percent, 125);
            assert_eq!(
                image.presentation.caption.as_deref(),
                (index == 1).then_some("Named caption")
            );
            assert_eq!(
                image.presentation.alignment,
                match index {
                    1 | 6 => ImageAlignment::Right,
                    8 => ImageAlignment::Center,
                    _ => ImageAlignment::Inline,
                },
            );
        }
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn cropped_and_distorted_writer_images_use_default_geometry() {
        for (height, clip) in [("1.25in", "rect(0in, 0.1in, 0in, 0in)"), ("1in", "auto")] {
            let body = format!(
                r#"<text:p text:style-name="P2"><draw:frame draw:style-name="fr1" text:anchor-type="as-char" svg:width="1.25in" svg:height="{height}"><draw:image xlink:href="Pictures/image.png"/></draw:frame></text:p>"#
            );
            let parsed = read_odt_bytes(&writer_image_test_package(&body, clip)).unwrap();
            let [Block::Image(image)] = parsed.sections[0].blocks.as_slice() else {
                panic!("image should import with defaults");
            };
            assert_eq!(image.presentation, ImagePresentation::default());
        }
    }

    fn writer_image_test_package(body: &str, clip: &str) -> Vec<u8> {
        let mut document = Document::new_untitled();
        document.sections[0].blocks.clear();
        let content = render_content_xml(&document, &BTreeMap::new()).unwrap()
            .replace(
                "</office:automatic-styles>",
                &format!(
                    r#"<style:style style:name="P2" style:family="paragraph"><style:paragraph-properties fo:text-align="center"/></style:style>
                        <style:style style:name="fr1" style:family="graphic"><style:graphic-properties fo:clip="{clip}" style:mirror="none"/></style:style>
                        </office:automatic-styles>"#
                ),
            )
            .replace("</office:text>", &format!("{body}</office:text>"));
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in [
            ("mimetype", ODT_MIME_TYPE.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", render_styles_xml(&document).as_bytes()),
            ("Pictures/image.png", SAMPLE_PNG),
        ] {
            writer
                .start_file(
                    name,
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
                )
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn remote_image_reference_imports_with_warning() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
            <office:document-content
              xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
              xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
              xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
              xmlns:xlink="http://www.w3.org/1999/xlink"
              office:version="1.3">
              <office:body><office:text>
                <text:p text:style-name="900w-image">
                  <draw:frame draw:name="remote.png">
                    <draw:image xlink:href="https://example.invalid/remote.png"/>
                  </draw:frame>
                </text:p>
              </office:text></office:body>
            </office:document-content>"#;
        let parsed = read_odt_bytes(&test_package_with_content(content)).expect("package parses");

        assert!(parsed.sections[0].blocks.is_empty());
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "odt_unsafe_image_href"));
    }

    fn sample_document() -> Document {
        let mut document = Document::new_untitled();
        document.meta.title = "ODT MVP Sample".to_string();
        document
            .register_style(Style {
                id: StyleId::from("caption"),
                name: "Caption".to_string(),
                kind: StyleKind::Paragraph,
                parent: None,
                properties: Default::default(),
            })
            .expect("style should register");
        document.assets.insert(
            "sample.png".to_string(),
            AssetRef {
                id: "sample.png".to_string(),
                media_type: "image/png".to_string(),
                byte_len: SAMPLE_PNG.len(),
                bytes: SAMPLE_PNG.to_vec(),
                original_name: Some("sample.png".to_string()),
            },
        );
        document.lists.insert(
            "tasks".to_string(),
            ListDefinition {
                ordered: false,
                marker: None,
            },
        );
        document.sections[0].blocks = vec![
            Block::Heading(Heading {
                bookmark_id: None,
                level: 1,
                inlines: vec![Inline::text("Sprint 003")],
            }),
            Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: StyleId::from("caption"),
                format: Default::default(),
                inlines: vec![
                    Inline {
                        text: "Bold العربية 中文 ".to_string(),
                        marks: vec![InlineMark::Bold],
                        link: None,
                        comment_ids: Vec::new(),
                        style: Default::default(),
                        field: None,
                        note_reference: None,
                        tracked_change: None,
                    },
                    Inline {
                        text: "linked text".to_string(),
                        marks: vec![InlineMark::Italic, InlineMark::Underline],
                        link: Some("https://example.invalid/reference".to_string()),
                        comment_ids: Vec::new(),
                        style: Default::default(),
                        field: None,
                        note_reference: None,
                        tracked_change: None,
                    },
                ],
            }),
            Block::List(ListBlock {
                definition_id: "tasks".to_string(),
                items: vec![
                    ListItem {
                        level: 1,
                        blocks: vec![Block::Paragraph(Paragraph {
                            bookmark_id: None,
                            style: StyleId::from("body"),
                            format: Default::default(),
                            inlines: vec![Inline::text("First item")],
                        })],
                    },
                    ListItem {
                        level: 1,
                        blocks: vec![Block::Paragraph(Paragraph {
                            bookmark_id: None,
                            style: StyleId::from("body"),
                            format: Default::default(),
                            inlines: vec![Inline::text("Second item")],
                        })],
                    },
                ],
            }),
            Block::Table(Table {
                column_widths: Vec::new(),
                rows: vec![
                    TableRow {
                        cells: vec![
                            TableCell {
                                presentation: Default::default(),
                                blocks: vec![Block::Paragraph(Paragraph {
                                    bookmark_id: None,
                                    style: StyleId::from("body"),
                                    format: Default::default(),
                                    inlines: vec![Inline::text("A1")],
                                })],
                            },
                            TableCell {
                                presentation: Default::default(),
                                blocks: vec![Block::Paragraph(Paragraph {
                                    bookmark_id: None,
                                    style: StyleId::from("body"),
                                    format: Default::default(),
                                    inlines: vec![Inline::text("B1")],
                                })],
                            },
                        ],
                    },
                    TableRow {
                        cells: vec![TableCell {
                            presentation: Default::default(),
                            blocks: vec![Block::Paragraph(Paragraph {
                                bookmark_id: None,
                                style: StyleId::from("body"),
                                format: Default::default(),
                                inlines: vec![Inline::text("A2")],
                            })],
                        }],
                    },
                ],
            }),
            Block::Image(ImageBlock {
                asset_id: "sample.png".to_string(),
                presentation: ImagePresentation {
                    alignment: ImageAlignment::Center,
                    scale_percent: 75,
                    caption: Some("Synthetic caption".to_string()),
                },
                alt_text: Some("Synthetic sample image".to_string()),
            }),
        ];
        document
    }

    fn test_package_with_content(content: &str) -> Vec<u8> {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file(
                "mimetype",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(ODT_MIME_TYPE.as_bytes()).unwrap();
        writer
            .start_file(
                "content.xml",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn test_package_with_text_body(body: &str) -> Vec<u8> {
        test_package_with_content(&format!(
            "<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
             xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
             xmlns:word900=\"urn:900labs:900word:metadata\">\
             <office:body><office:text>{body}</office:text></office:body></office:document-content>"
        ))
    }

    fn content_xml_from_package(bytes: &[u8]) -> String {
        let cursor = Cursor::new(bytes);
        let mut archive = ZipArchive::new(cursor).unwrap();
        let mut content = String::new();
        archive
            .by_name("content.xml")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        content
    }

    fn test_package_with_content_and_styles(content: &str, styles: &str) -> Vec<u8> {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file(
                "mimetype",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(ODT_MIME_TYPE.as_bytes()).unwrap();
        writer
            .start_file(
                "content.xml",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
        writer
            .start_file(
                "styles.xml",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(styles.as_bytes()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn test_package_without_mimetype(content: &str) -> Vec<u8> {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file(
                "content.xml",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn test_package_with_image(image: Vec<u8>) -> Vec<u8> {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file(
                "mimetype",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(ODT_MIME_TYPE.as_bytes()).unwrap();
        writer
            .start_file(
                "content.xml",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"/>"#,
            )
            .unwrap();
        writer
            .start_file(
                "Pictures/image.png",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(&image).unwrap();
        writer.finish().unwrap().into_inner()
    }
}
