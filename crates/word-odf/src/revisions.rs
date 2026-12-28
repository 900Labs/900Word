use super::{
    decode_general_ref, escape_xml, escape_xml_attribute, inline_style_from_text_style,
    is_supported_generated_text_style, marks_from_text_style, render_inline, sanitize_text_href,
    section_is_visible, style_xml_attribute, text_styles::TextStyles, tracked_change_kind_name,
    xml_error, ActiveText, OdtError, IMAGE_TEXT_NAMESPACE as TEXT, OFFICE_NAMESPACE as OFFICE,
    PRIVATE_REGION_NAMESPACE as PRIVATE, XLINK_NAMESPACE as XLINK,
};
use jiff::{civil::Date, tz::Offset, Timestamp};
use quick_xml::{
    events::{BytesStart, Event},
    name::{Namespace, NamespaceResolver, ResolveResult},
    NsReader,
};
use std::collections::{BTreeMap, BTreeSet};
use word_core::{
    normalize_comment_author, validate_tracked_change_id, Block, Inline, InlineMark, InlineStyle,
    ParagraphBreakSide, TrackedChange, TrackedChangeKind, DEFAULT_TRACKED_CHANGE_AUTHOR,
};

const PART: &str = "content.xml";
const XML: Namespace<'static> = Namespace(b"http://www.w3.org/XML/1998/namespace");
const DC: Namespace<'static> = Namespace(b"http://purl.org/dc/elements/1.1/");
const TABLE: Namespace<'static> = Namespace(b"urn:oasis:names:tc:opendocument:xmlns:table:1.0");
const MAX_REGIONS: usize = 512;
const MAX_DELETION_BYTES: usize = 64 * 1024;
const MAX_DELETION_RUNS: usize = 512;
const MAX_ID_BYTES: usize = 64;
const MAX_BOUNDARY_METADATA_BYTES: usize = 1024;
const BEFORE_ATTRIBUTE: &[u8] = b"paragraph-break-before";
const AFTER_ATTRIBUTE: &[u8] = b"paragraph-break-after";

#[derive(Debug, Default)]
pub(super) struct ParagraphBoundaries {
    before: Option<TrackedChange>,
    after: Option<TrackedChange>,
}

impl ParagraphBoundaries {
    pub(super) fn read(
        start: &BytesStart<'_>,
        resolver: &NamespaceResolver,
        allowed: bool,
    ) -> Result<(Self, bool), OdtError> {
        let mut boundaries = Self::default();
        let mut invalid = false;
        for (attr, side, change) in [
            (
                BEFORE_ATTRIBUTE,
                ParagraphBreakSide::Before,
                &mut boundaries.before,
            ),
            (
                AFTER_ATTRIBUTE,
                ParagraphBreakSide::After,
                &mut boundaries.after,
            ),
        ] {
            if let Some(value) = style_attr(start, resolver, PRIVATE, attr)? {
                if allowed && value.len() <= MAX_BOUNDARY_METADATA_BYTES {
                    *change = serde_json::from_str::<TrackedChange>(&value)
                        .ok()
                        .filter(|change| {
                            boundary_ordinal(change, side).is_some()
                                && valid_change_identity(change)
                        });
                }
                invalid |= change.is_none();
            }
        }
        Ok((boundaries, invalid))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.before.is_none() && self.after.is_none()
    }

    pub(super) fn append_to(self, inlines: &mut Vec<Inline>) {
        if let Some(change) = self.before {
            if let Some(ordinal) = boundary_ordinal(&change, ParagraphBreakSide::Before) {
                inlines.insert(
                    0,
                    Inline::tracked_paragraph_break(change, ordinal, ParagraphBreakSide::Before),
                );
            }
        }
        if let Some(change) = self.after {
            if let Some(ordinal) = boundary_ordinal(&change, ParagraphBreakSide::After) {
                inlines.push(Inline::tracked_paragraph_break(
                    change,
                    ordinal,
                    ParagraphBreakSide::After,
                ));
            }
        }
    }
}

pub(super) fn render_boundaries(
    inlines: &[Inline],
    standard: bool,
) -> Result<(String, &[Inline]), OdtError> {
    let before = paragraph_boundary(inlines, ParagraphBreakSide::Before);
    let after = paragraph_boundary(inlines, ParagraphBreakSide::After);
    if before.is_none() && after.is_none() {
        return Ok((String::new(), inlines));
    }
    if standard {
        return Err(OdtError::UnsupportedTrackedChange);
    }
    let mut attrs = String::new();
    for (attr, change) in [
        ("paragraph-break-before", before),
        ("paragraph-break-after", after),
    ] {
        if let Some(change) = change {
            let json = serde_json::to_string(change).map_err(|error| xml_error(PART, error))?;
            if json.len() > MAX_BOUNDARY_METADATA_BYTES || !valid_change_identity(change) {
                return Err(OdtError::UnsupportedTrackedChange);
            }
            attrs.push_str(&format!(
                " word900:{attr}=\"{}\"",
                escape_xml_attribute(&json)
            ));
        }
    }
    let start = usize::from(before.is_some());
    let end = inlines.len() - usize::from(after.is_some());
    Ok((attrs, &inlines[start..end]))
}

fn boundary_ordinal(change: &TrackedChange, expected: ParagraphBreakSide) -> Option<u16> {
    match change.kind {
        TrackedChangeKind::ParagraphBreak { ordinal, side } if side == expected => Some(ordinal),
        _ => None,
    }
}

fn valid_change_identity(change: &TrackedChange) -> bool {
    validate_tracked_change_id(&change.id).is_ok_and(|id| id == change.id)
        && normalize_comment_author(Some(&change.author))
            .is_ok_and(|author| author == change.author)
}

fn paragraph_boundary(inlines: &[Inline], side: ParagraphBreakSide) -> Option<&TrackedChange> {
    let edge = match side {
        ParagraphBreakSide::Before => inlines.first(),
        ParagraphBreakSide::After => inlines.last(),
    }?;
    let change = edge.paragraph_break_change()?;
    boundary_ordinal(change, side)?;
    Some(change)
}

fn paired_boundaries(blocks: &[Block]) -> BTreeSet<usize> {
    let mut pairs = BTreeMap::new();
    for (left_index, neighbors) in blocks.windows(2).enumerate() {
        let [Block::Paragraph(left), Block::Paragraph(right)] = neighbors else {
            continue;
        };
        let Some(after) = paragraph_boundary(&left.inlines, ParagraphBreakSide::After) else {
            continue;
        };
        let Some(before) = paragraph_boundary(&right.inlines, ParagraphBreakSide::Before) else {
            continue;
        };
        let Some(ordinal) = boundary_ordinal(after, ParagraphBreakSide::After) else {
            continue;
        };
        if boundary_ordinal(before, ParagraphBreakSide::Before) == Some(ordinal)
            && before.id == after.id
            && before.author == after.author
            && before.created_at == after.created_at
        {
            match pairs.entry((after.id.as_str(), ordinal)) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(Some(left_index));
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    entry.insert(None);
                }
            }
        }
    }
    pairs.into_values().flatten().collect()
}

pub(super) fn drop_unpaired_boundaries(blocks: &mut [Block]) -> bool {
    let pairs = paired_boundaries(blocks);
    keep_native_boundary_pairs(blocks, &pairs)
}

pub(super) fn discard_native_boundaries(blocks: &mut [Block]) {
    keep_native_boundary_pairs(blocks, &BTreeSet::new());
}

fn keep_native_boundary_pairs(blocks: &mut [Block], pairs: &BTreeSet<usize>) -> bool {
    let mut dropped = false;
    for (index, block) in blocks.iter_mut().enumerate() {
        let Block::Paragraph(paragraph) = block else {
            continue;
        };
        if paragraph_boundary(&paragraph.inlines, ParagraphBreakSide::After).is_some()
            && !pairs.contains(&index)
        {
            paragraph.inlines.pop();
            dropped = true;
        }
        if paragraph_boundary(&paragraph.inlines, ParagraphBreakSide::Before).is_some()
            && !index
                .checked_sub(1)
                .is_some_and(|left| pairs.contains(&left))
        {
            paragraph.inlines.remove(0);
            dropped = true;
        }
    }
    dropped
}

#[derive(Default)]
pub(super) struct Writer {
    pub standard: bool,
    declarations: String,
    changes: BTreeMap<String, TrackedChange>,
    count: usize,
}

impl Writer {
    pub(super) fn new(standard: bool) -> Self {
        Self {
            standard,
            ..Self::default()
        }
    }

    pub(super) fn insertion(
        &mut self,
        change: &TrackedChange,
        inlines: &[Inline],
    ) -> Result<String, OdtError> {
        if !is_text_group(inlines) {
            return Err(OdtError::UnsupportedTrackedChange);
        }
        self.add(change, "")
    }

    pub(super) fn deleted_group(
        &mut self,
        change: &TrackedChange,
        inlines: &[Inline],
        date: Date,
    ) -> Result<String, OdtError> {
        if inlines.len() > MAX_DELETION_RUNS || !is_text_group(inlines) {
            return Err(OdtError::UnsupportedTrackedChange);
        }
        let length = inlines.iter().fold(0_usize, |length, inline| {
            length.saturating_add(inline.text.len())
        });
        if length == 0 || length > MAX_DELETION_BYTES {
            return Err(OdtError::UnsupportedTrackedChange);
        }
        let mut payload = String::from("<text:p>");
        for inline in inlines {
            payload.push_str(&render_inline(inline, None, date, true));
        }
        payload.push_str("</text:p>");
        self.add(change, &payload)
    }

    fn add(&mut self, change: &TrackedChange, payload: &str) -> Result<String, OdtError> {
        let model_id = validate_tracked_change_id(&change.id)
            .map_err(|_| OdtError::UnsupportedTrackedChange)?;
        let author = normalize_comment_author(Some(&change.author))
            .map_err(|_| OdtError::UnsupportedTrackedChange)?;
        if self.count >= MAX_REGIONS
            || model_id != change.id
            || self
                .changes
                .get(&model_id)
                .is_some_and(|earlier| earlier != change)
        {
            return Err(OdtError::UnsupportedTrackedChange);
        }
        self.changes
            .entry(model_id.clone())
            .or_insert_with(|| change.clone());
        self.count += 1;
        let id = format!("ct900w{}", self.count);
        let kind = tracked_change_kind_name(change.kind);
        self.declarations.push_str(&format!(
            "<text:changed-region xml:id=\"{id}\" text:id=\"{id}\" word900:change-id=\"{}\">\
             <text:{kind}><office:change-info><dc:creator>{}</dc:creator><dc:date>{}</dc:date>\
             </office:change-info>{payload}</text:{kind}></text:changed-region>",
            escape_xml_attribute(&model_id),
            escape_xml(&author),
            change.created_at.display_with_offset(Offset::UTC),
        ));
        Ok(id)
    }

    pub(super) fn render(self, recording: bool) -> String {
        if !self.standard || (self.declarations.is_empty() && !recording) {
            return String::new();
        }
        format!(
            "<text:tracked-changes text:track-changes=\"{recording}\">{}</text:tracked-changes>",
            self.declarations
        )
    }
}

fn is_text_group(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| !inline.text.is_empty())
        && inlines.iter().all(|inline| {
            inline.field.is_none()
                && inline.note_reference.is_none()
                && inline.comment_ids.is_empty()
        })
}

#[derive(Debug)]
pub(super) enum Marker {
    Begin(TrackedChange),
    End,
    Deletion(Vec<Inline>),
}

#[derive(Debug, Default)]
pub(super) struct Revisions {
    pub markers: BTreeMap<u64, Marker>,
    pub recording: Option<bool>,
    pub unsupported: bool,
}

#[derive(Default)]
struct RegionUse {
    start: Option<(u64, u64)>,
    end: Option<(u64, u64)>,
    point: Option<u64>,
    ambiguous: bool,
}

struct Region {
    model_id: Option<String>,
    kind: TrackedChangeKind,
    author: String,
    date: Timestamp,
    deleted: Vec<Inline>,
    uses: RegionUse,
}

#[derive(Clone, Copy)]
enum Scope {
    Root,
    Body,
    Text,
    Container,
    Paragraph(u64),
    Ignore,
}

fn next<'a>(reader: &mut NsReader<&'a [u8]>) -> Result<Event<'a>, OdtError> {
    reader.read_event().map_err(|err| xml_error(PART, err))
}

fn skip(reader: &mut NsReader<&[u8]>, tag: &BytesStart<'_>) -> Result<(), OdtError> {
    reader
        .read_to_end(tag.name())
        .map_err(|err| xml_error(PART, err))?;
    Ok(())
}

fn style_attr(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    namespace: Namespace<'_>,
    name: &[u8],
) -> Result<Option<String>, OdtError> {
    style_xml_attribute(tag, resolver, namespace, name)
}

fn qname_is(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    namespace: Namespace<'_>,
    name: &[u8],
) -> bool {
    let (ns, local) = resolver.resolve_element(tag.name());
    ns == ResolveResult::Bound(namespace) && local.as_ref() == name
}

fn safe_wire_id(value: &str) -> bool {
    value.len() <= MAX_ID_BYTES
        && value
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

impl Revisions {
    pub(super) fn read(content: &str, styles: &TextStyles) -> Result<Self, OdtError> {
        let mut result = Self::default();
        // Every standard declaration contains this required ASCII local name.
        if !content.contains("tracked-changes") {
            return Ok(result);
        }
        let mut reader = NsReader::from_str(content);
        let mut stack = Vec::new();
        let mut regions = BTreeMap::new();
        let mut reserved_ids = BTreeSet::new();
        let mut saw_declarations = false;
        let mut ambiguous_declarations = false;
        let mut open_range = None::<String>;
        loop {
            let event = next(&mut reader)?;
            match event {
                Event::Start(ref tag) | Event::Empty(ref tag) => {
                    let resolver = reader.resolver();
                    let (ns, name) = resolver.resolve_element(tag.name());
                    let start = matches!(event, Event::Start(_));
                    let parent = stack.last().copied();
                    let pos = reader.buffer_position();
                    if matches!(parent, Some(Scope::Text))
                        && ns == ResolveResult::Bound(TEXT)
                        && name.as_ref() == b"tracked-changes"
                    {
                        ambiguous_declarations |= saw_declarations;
                        if !saw_declarations {
                            let recording = style_attr(tag, resolver, TEXT, b"track-changes")?;
                            result.recording = recording
                                .as_deref()
                                .map_or(Some(true), super::parse_odf_boolean);
                            result.unsupported |= result.recording.is_none();
                            if start {
                                result.unsupported |=
                                    !read_declarations(&mut reader, tag, styles, &mut regions)?;
                            }
                        } else if start {
                            skip(&mut reader, tag)?;
                        }
                        saw_declarations = true;
                        continue;
                    }
                    if let Some(Scope::Paragraph(paragraph)) = parent {
                        let text_element = ns == ResolveResult::Bound(TEXT);
                        if text_element
                            && matches!(name.as_ref(), b"change-start" | b"change-end" | b"change")
                        {
                            let id = style_attr(tag, resolver, TEXT, b"change-id")?;
                            if matches!(name.as_ref(), b"change-start" | b"change") {
                                invalidate_open_range(&mut regions, open_range.as_deref());
                            }
                            if let Some(region) = id.as_deref().and_then(|id| regions.get_mut(id)) {
                                let duplicate = match name.as_ref() {
                                    b"change-start" => {
                                        region.uses.start.replace((pos, paragraph)).is_some()
                                    }
                                    b"change-end" => {
                                        region.uses.end.replace((pos, paragraph)).is_some()
                                    }
                                    _ => region.uses.point.replace(pos).is_some(),
                                };
                                region.uses.ambiguous |= start
                                    || duplicate
                                    || (open_range.is_some()
                                        && matches!(name.as_ref(), b"change-start" | b"change"));
                                if name.as_ref() == b"change-start" && !start {
                                    open_range = id;
                                } else if name.as_ref() == b"change-end" && id == open_range {
                                    open_range = None;
                                }
                            } else {
                                result.unsupported = true;
                            }
                        } else if text_element && name.as_ref() == b"span" {
                            if let Some(id) = super::attr_value_exact(tag, b"word900:change-id")?
                                .and_then(|id| validate_tracked_change_id(&id).ok())
                            {
                                invalidate_open_range(&mut regions, open_range.as_deref());
                                if reserved_ids.len() >= MAX_REGIONS && !reserved_ids.contains(&id)
                                {
                                    ambiguous_declarations = true;
                                } else {
                                    reserved_ids.insert(id);
                                }
                            }
                        } else if !text_element
                            || !matches!(
                                name.as_ref(),
                                b"a" | b"s" | b"line-break" | b"tab" | b"soft-page-break"
                            )
                        {
                            // An inline revision cannot own an image, anchor, note,
                            // field or other independently structured object.
                            invalidate_open_range(&mut regions, open_range.as_deref());
                        }
                    }
                    if start {
                        stack.push(scope(parent, tag, resolver, pos)?);
                    }
                }
                Event::End(_) => {
                    stack.pop();
                }
                Event::Eof => break,
                _ => {}
            }
        }
        if ambiguous_declarations {
            result.unsupported = true;
            result.recording = None;
        } else {
            result.resolve(regions, reserved_ids);
        }
        Ok(result)
    }

    fn resolve(&mut self, regions: BTreeMap<String, Region>, mut reserved: BTreeSet<String>) {
        let legacy = reserved.clone();
        let mut identities = BTreeMap::new();
        let mut overlapping = BTreeSet::new();
        let mut intervals = Vec::new();
        for region in regions.values() {
            if let Some(id) = &region.model_id {
                reserved.insert(id.clone());
                let signature = (region.kind, region.author.as_str(), region.date);
                let previous = identities.entry(id).or_insert(Some(signature));
                if *previous != Some(signature) {
                    *previous = None;
                }
            }
            if let Some(range) = insertion_range(region) {
                intervals.push(range);
            }
        }
        intervals.sort_unstable();
        let mut previous = None;
        for &(start, end) in &intervals {
            if let Some((prior_start, prior_end)) = previous {
                if start < prior_end {
                    overlapping.insert(prior_start);
                    overlapping.insert(start);
                }
                if prior_end >= end {
                    continue;
                }
            }
            previous = Some((start, end));
        }
        let accepted_model_ids: BTreeSet<_> = identities
            .into_iter()
            .filter_map(|(id, signature)| {
                (signature.is_some() && !legacy.contains(id)).then_some(id.clone())
            })
            .collect();
        let mut next_id = 1;
        for region in regions.into_values() {
            let insertion =
                insertion_range(&region).filter(|(start, _)| !overlapping.contains(start));
            let deletion = region.uses.point.filter(|point| {
                region.kind == TrackedChangeKind::Deletion
                    && !region.uses.ambiguous
                    && region.uses.start.is_none()
                    && region.uses.end.is_none()
                    && !intervals
                        .iter()
                        .any(|(start, end)| start < point && point < end)
            });
            if insertion.is_none() && deletion.is_none() {
                self.unsupported = true;
                continue;
            }
            if region
                .model_id
                .as_ref()
                .is_some_and(|id| !accepted_model_ids.contains(id))
            {
                self.unsupported = true;
            }
            let id = match region.model_id {
                Some(id) if accepted_model_ids.contains(&id) => id,
                _ => loop {
                    let id = format!("chg-odt-{next_id}");
                    next_id += 1;
                    if reserved.insert(id.clone()) {
                        break id;
                    }
                },
            };
            let change = TrackedChange {
                id,
                kind: region.kind,
                author: region.author,
                created_at: region.date,
            };
            if let Some((start, end)) = insertion {
                self.markers.insert(start, Marker::Begin(change));
                self.markers.insert(end, Marker::End);
            } else if let Some(point) = deletion {
                let mut inlines = region.deleted;
                for inline in &mut inlines {
                    inline.tracked_change = Some(change.clone());
                }
                self.markers.insert(point, Marker::Deletion(inlines));
            }
        }
    }
}

fn invalidate_open_range(regions: &mut BTreeMap<String, Region>, id: Option<&str>) {
    if let Some(region) = id.and_then(|id| regions.get_mut(id)) {
        region.uses.ambiguous = true;
    }
}

fn insertion_range(region: &Region) -> Option<(u64, u64)> {
    let (start, first) = region.uses.start?;
    let (end, last) = region.uses.end?;
    (region.kind == TrackedChangeKind::Insertion
        && !region.uses.ambiguous
        && region.uses.point.is_none()
        && first == last
        && start < end)
        .then_some((start, end))
}

fn read_declarations(
    reader: &mut NsReader<&[u8]>,
    container: &BytesStart<'_>,
    styles: &TextStyles,
    regions: &mut BTreeMap<String, Region>,
) -> Result<bool, OdtError> {
    let mut valid = true;
    let mut seen = BTreeSet::new();
    let mut count = 0;
    loop {
        let event = next(reader)?;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let start = matches!(event, Event::Start(_));
                count += 1;
                if count > MAX_REGIONS {
                    regions.clear();
                    if start {
                        skip(reader, tag)?;
                    }
                    skip(reader, container)?;
                    return Ok(false);
                }
                let resolver = reader.resolver();
                if !qname_is(tag, resolver, TEXT, b"changed-region") {
                    valid = false;
                    if start {
                        skip(reader, tag)?;
                    }
                    continue;
                }
                let text_id = style_attr(tag, resolver, TEXT, b"id")?;
                let xml_id = style_attr(tag, resolver, XML, b"id")?;
                let model_id = style_attr(tag, resolver, PRIVATE, b"change-id")?
                    .and_then(|id| validate_tracked_change_id(&id).ok());
                let id = match (text_id, xml_id) {
                    (Some(a), Some(b)) if a == b => Some(a),
                    (Some(id), None) | (None, Some(id)) => Some(id),
                    (Some(a), Some(b)) => {
                        // Conflicting aliases cannot identify any region, including
                        // an earlier definition that used either alias.
                        for id in [a, b] {
                            if safe_wire_id(&id) {
                                regions.remove(&id);
                                seen.insert(id);
                            }
                        }
                        None
                    }
                    _ => None,
                };
                let Some(id) = id.filter(|id| safe_wire_id(id)) else {
                    valid = false;
                    if start {
                        skip(reader, tag)?;
                    }
                    continue;
                };
                if !seen.insert(id.clone()) {
                    regions.remove(&id);
                    valid = false;
                    if start {
                        skip(reader, tag)?;
                    }
                    continue;
                }
                if !start {
                    valid = false;
                    continue;
                }
                if let Some(region) = read_region(reader, styles, model_id)? {
                    regions.insert(id, region);
                } else {
                    valid = false;
                }
            }
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::End(_) | Event::Eof => return Ok(valid),
            _ => valid = false,
        }
    }
}

fn read_region(
    reader: &mut NsReader<&[u8]>,
    styles: &TextStyles,
    model_id: Option<String>,
) -> Result<Option<Region>, OdtError> {
    let mut region = None;
    let mut valid = true;
    loop {
        match next(reader)? {
            Event::Start(tag) => {
                let resolver = reader.resolver();
                let (ns, name) = resolver.resolve_element(tag.name());
                let kind = match (ns, name.as_ref()) {
                    (ResolveResult::Bound(TEXT), b"insertion") => {
                        Some(TrackedChangeKind::Insertion)
                    }
                    (ResolveResult::Bound(TEXT), b"deletion") => Some(TrackedChangeKind::Deletion),
                    _ => None,
                };
                if let Some(kind) = kind.filter(|_| region.is_none() && valid) {
                    let merge = style_attr(&tag, resolver, TEXT, b"merge-last-paragraph")?;
                    if merge
                        .as_deref()
                        .is_none_or(|value| super::parse_odf_boolean(value) == Some(true))
                    {
                        region = read_change_body(reader, styles, kind)?;
                        valid &= region.is_some();
                        continue;
                    }
                }
                skip(reader, &tag)?;
                valid = false;
            }
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::End(_) | Event::Eof => {
                return Ok(if valid {
                    region.map(|mut region| {
                        region.model_id = model_id;
                        region
                    })
                } else {
                    None
                });
            }
            _ => valid = false,
        }
    }
}

fn read_change_body(
    reader: &mut NsReader<&[u8]>,
    styles: &TextStyles,
    kind: TrackedChangeKind,
) -> Result<Option<Region>, OdtError> {
    let mut info = None;
    let mut deleted = None;
    let mut valid = true;
    loop {
        match next(reader)? {
            Event::Start(tag) => {
                let resolver = reader.resolver();
                if valid && info.is_none() && qname_is(&tag, resolver, OFFICE, b"change-info") {
                    info = read_change_info(reader)?;
                    valid &= info.is_some();
                } else if valid
                    && info.is_some()
                    && deleted.is_none()
                    && kind == TrackedChangeKind::Deletion
                    && qname_is(&tag, resolver, TEXT, b"p")
                {
                    let paragraph_style = style_attr(&tag, resolver, TEXT, b"style-name")?;
                    if matches!(paragraph_style.as_deref(), None | Some("Standard" | "body")) {
                        deleted = read_deleted_paragraph(reader, styles)?;
                    } else {
                        skip(reader, &tag)?;
                    }
                    valid &= deleted.as_ref().is_some_and(|inlines| !inlines.is_empty());
                } else {
                    skip(reader, &tag)?;
                    valid = false;
                }
            }
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::End(_) | Event::Eof => {
                if !valid || (kind == TrackedChangeKind::Deletion && deleted.is_none()) {
                    return Ok(None);
                }
                return Ok(info.map(|(author, date)| Region {
                    model_id: None,
                    kind,
                    author,
                    date,
                    deleted: deleted.unwrap_or_default(),
                    uses: RegionUse::default(),
                }));
            }
            _ => valid = false,
        }
    }
}

fn read_change_info(reader: &mut NsReader<&[u8]>) -> Result<Option<(String, Timestamp)>, OdtError> {
    let mut author = None;
    let mut date = None;
    let mut valid = true;
    loop {
        match next(reader)? {
            Event::Start(tag) => {
                let resolver = reader.resolver();
                let creator = qname_is(&tag, resolver, DC, b"creator");
                let timestamp = qname_is(&tag, resolver, DC, b"date");
                let value = reader
                    .read_text(tag.name())
                    .map_err(|error| xml_error(PART, error))?;
                let value = value.decode().map_err(|error| xml_error(PART, error))?;
                if value.len() > MAX_DELETION_BYTES || value.contains('<') {
                    valid = false;
                    continue;
                }
                let value = quick_xml::escape::unescape(&value).ok();
                if creator && author.is_none() {
                    author = value.and_then(|value| normalize_comment_author(Some(&value)).ok());
                    valid &= author.is_some();
                } else if timestamp && date.is_none() {
                    date = value.as_deref().and_then(parse_revision_timestamp);
                    valid &= date.is_some();
                } else {
                    valid = false;
                }
            }
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::End(_) | Event::Eof => {
                return Ok(if valid {
                    date.map(|date| {
                        (
                            author.unwrap_or_else(|| DEFAULT_TRACKED_CHANGE_AUTHOR.to_owned()),
                            date,
                        )
                    })
                } else {
                    None
                });
            }
            _ => valid = false,
        }
    }
}

fn parse_revision_timestamp(value: &str) -> Option<Timestamp> {
    if value.len() > 64 {
        return None;
    }
    if let Ok(timestamp) = value.parse::<Timestamp>() {
        return Some(timestamp);
    }
    // Writer 7.4 saves midnight as a calendar date. Like Writer's offset-free
    // date-times, interpret it in UTC because the file contains no offset.
    if value.len() == 10 {
        let day = value.parse::<Date>().ok()?;
        if day.to_string() == value {
            return Offset::UTC.to_timestamp(day.at(0, 0, 0, 0)).ok();
        }
        return None;
    }
    format!("{value}Z").parse().ok()
}

#[derive(Clone, Copy)]
enum InlineWrapper {
    Span,
    Link,
}

fn read_deleted_paragraph(
    reader: &mut NsReader<&[u8]>,
    styles: &TextStyles,
) -> Result<Option<Vec<Inline>>, OdtError> {
    let mut paragraph = ActiveText::paragraph("body".into(), Default::default(), None);
    let mut wrappers = Vec::new();
    let mut length = 0_usize;
    let mut valid = true;
    loop {
        match next(reader)? {
            Event::Start(tag) => {
                let resolver = reader.resolver();
                if valid && qname_is(&tag, resolver, TEXT, b"span") {
                    let name = style_attr(&tag, resolver, TEXT, b"style-name")?;
                    if let Some((marks, style)) = deleted_style(name.as_deref(), styles) {
                        paragraph.flush();
                        paragraph.mark_stack.push(marks);
                        paragraph.style_stack.push(style);
                        wrappers.push(InlineWrapper::Span);
                        continue;
                    }
                } else if valid && qname_is(&tag, resolver, TEXT, b"a") {
                    let href = style_attr(&tag, resolver, XLINK, b"href")?;
                    if let Some(link) = href.as_deref().and_then(sanitize_text_href) {
                        paragraph.flush();
                        paragraph.link_stack.push(Some(link));
                        wrappers.push(InlineWrapper::Link);
                        continue;
                    }
                }
                skip(reader, &tag)?;
                valid = false;
            }
            Event::Empty(tag) if valid => {
                let resolver = reader.resolver();
                let (ns, name) = resolver.resolve_element(tag.name());
                if ns != ResolveResult::Bound(TEXT) {
                    valid = false;
                    continue;
                }
                match name.as_ref() {
                    b"s" => {
                        let count = style_attr(&tag, resolver, TEXT, b"c")?
                            .map_or(Some(1), |value| value.parse::<usize>().ok())
                            .filter(|&count| {
                                count > 0 && count <= MAX_DELETION_BYTES.saturating_sub(length)
                            });
                        if let Some(count) = count {
                            length += count;
                            paragraph.text.extend(std::iter::repeat_n(' ', count));
                        } else {
                            valid = false;
                        }
                    }
                    b"line-break" | b"tab" => {
                        let value = if name.as_ref() == b"line-break" {
                            "\n"
                        } else {
                            "\t"
                        };
                        valid &= append_deleted_text(&mut paragraph, &mut length, value);
                    }
                    _ => valid = false,
                }
            }
            Event::Text(text) if valid => {
                let text = text
                    .xml10_content()
                    .map_err(|error| xml_error(PART, error))?;
                valid &= append_deleted_text(&mut paragraph, &mut length, &text);
            }
            Event::CData(text) if valid => {
                let text = text
                    .xml10_content()
                    .map_err(|error| xml_error(PART, error))?;
                valid &= append_deleted_text(&mut paragraph, &mut length, &text);
            }
            Event::GeneralRef(reference) if valid => {
                let name = reference
                    .xml10_content()
                    .map_err(|error| xml_error(PART, error))?;
                valid &= decode_general_ref(&name)
                    .is_some_and(|text| append_deleted_text(&mut paragraph, &mut length, &text));
            }
            Event::End(_) => {
                paragraph.flush();
                match wrappers.pop() {
                    Some(InlineWrapper::Span) => {
                        paragraph.mark_stack.pop();
                        paragraph.style_stack.pop();
                    }
                    Some(InlineWrapper::Link) => {
                        paragraph.link_stack.pop();
                    }
                    None => {
                        return Ok((valid && paragraph.inlines.len() <= MAX_DELETION_RUNS)
                            .then_some(paragraph.inlines));
                    }
                }
            }
            Event::Eof => return Ok(None),
            _ => {}
        }
        valid &= paragraph.inlines.len() <= MAX_DELETION_RUNS;
    }
}

fn append_deleted_text(paragraph: &mut ActiveText, length: &mut usize, text: &str) -> bool {
    if text.len() > MAX_DELETION_BYTES.saturating_sub(*length) {
        return false;
    }
    *length += text.len();
    paragraph.text.push_str(text);
    true
}

fn deleted_style(
    name: Option<&str>,
    styles: &TextStyles,
) -> Option<(Vec<InlineMark>, InlineStyle)> {
    match name {
        None => Some((Vec::new(), InlineStyle::default())),
        Some(name) if is_supported_generated_text_style(name) => Some((
            marks_from_text_style(name),
            inline_style_from_text_style(name),
        )),
        Some(name) => {
            let style = styles.get(name)?;
            let marks = if style.bold {
                vec![InlineMark::Bold]
            } else {
                Vec::new()
            };
            Some((marks, style.inline.clone()))
        }
    }
}
fn scope(
    parent: Option<Scope>,
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    pos: u64,
) -> Result<Scope, OdtError> {
    let (ns, name) = resolver.resolve_element(tag.name());
    Ok(match (parent, ns, name.as_ref()) {
        (None, ResolveResult::Bound(OFFICE), b"document-content") => Scope::Root,
        (Some(Scope::Root), ResolveResult::Bound(OFFICE), b"body") => Scope::Body,
        (Some(Scope::Body), ResolveResult::Bound(OFFICE), b"text") => Scope::Text,
        (Some(Scope::Text | Scope::Container), ResolveResult::Bound(TEXT), b"p" | b"h") => {
            Scope::Paragraph(pos)
        }
        (Some(Scope::Text | Scope::Container), ResolveResult::Bound(TEXT), b"section")
            if section_is_visible(tag)? =>
        {
            Scope::Container
        }
        (
            Some(Scope::Text | Scope::Container),
            ResolveResult::Bound(TEXT),
            b"list" | b"list-item",
        )
        | (
            Some(Scope::Text | Scope::Container),
            ResolveResult::Bound(TABLE),
            b"table" | b"table-row" | b"table-cell",
        ) => Scope::Container,
        (Some(Scope::Paragraph(paragraph)), ResolveResult::Bound(TEXT), b"span" | b"a") => {
            Scope::Paragraph(paragraph)
        }
        _ => Scope::Ignore,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_timestamp_preserves_offsets_and_reads_writer_midnight_dates() {
        let midnight = "2026-01-01T00:00:00Z".parse::<Timestamp>().unwrap();
        for value in [
            "2026-01-01",
            "2026-01-01T00:00:00",
            "2025-12-31T23:00:00-01:00",
        ] {
            assert_eq!(parse_revision_timestamp(value), Some(midnight), "{value}");
        }
        for value in [
            "2026-02-29",
            "2026-13-01",
            "2026-1-01",
            "2026-01",
            "2026-01-01Z",
        ] {
            assert_eq!(parse_revision_timestamp(value), None, "{value}");
        }
    }
}
