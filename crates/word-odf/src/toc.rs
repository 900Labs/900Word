use super::{
    decode_general_ref, escape_xml, sanitize_bookmark_id, section_is_visible, xml_error, OdtError,
    ParseState, OFFICE_NAMESPACE, STYLE_NAMESPACE,
};
use quick_xml::{
    events::{BytesStart, Event},
    name::{Namespace, NamespaceResolver, ResolveResult},
    NsReader, XmlVersion,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use word_core::{
    Block, Document, Heading, TableOfContents, TableOfContentsEntry, TrackedChangeKind,
    MAX_TABLE_OF_CONTENTS_ENTRIES, MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS,
    MAX_TABLE_OF_CONTENTS_TITLE_CHARS,
};

const TEXT: Namespace<'static> = Namespace(b"urn:oasis:names:tc:opendocument:xmlns:text:1.0");
const XLINK: Namespace<'static> = Namespace(b"http://www.w3.org/1999/xlink");
const TITLE_STYLE: &str = "Word900TOCTitle";
const ENTRY_STYLES: [&str; 3] = ["Word900TOCLevel1", "Word900TOCLevel2", "Word900TOCLevel3"];
const OUTLINE_NAME: &str = "Word900Contents";
const MANUAL_NAME: &str = "Word900ManualContents";
const MAX_INDEX_TEMPLATES: usize = 10;

pub(super) fn writer_heading_alias(value: &str) -> bool {
    let Some((index, reference)) = value
        .strip_prefix("__RefHeading___Toc")
        .and_then(|suffix| suffix.split_once('_'))
    else {
        return false;
    };
    [index, reference].into_iter().all(|number| {
        !number.is_empty() && number.len() <= 20 && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

pub(super) fn is_writer_heading_marker(
    start: &BytesStart<'_>,
    resolver: &NamespaceResolver,
) -> Result<bool, OdtError> {
    Ok(text_name(start, resolver, b"bookmark-start")
        && attribute(start, resolver, TEXT, b"name")?
            .as_deref()
            .is_some_and(writer_heading_alias))
}

pub(super) fn neutral_writer_index_tabs(
    start: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    parent: Option<&str>,
) -> Result<bool, OdtError> {
    let (namespace, local) = resolver.resolve_element(start.name());
    Ok(parent.is_some_and(|parent| ENTRY_STYLES.contains(&parent))
        && namespace == ResolveResult::Bound(STYLE_NAMESPACE)
        && local.as_ref() == b"tab-stops"
        && only_style_attributes(start, resolver, &[])?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Outline,
    Manual,
}

pub(super) fn live_export(document: &Document) -> Option<(usize, Mode)> {
    let [section] = document.sections.as_slice() else {
        return None;
    };
    let mut indexes = section
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(index, block)| {
            if let Block::TableOfContents(toc) = block {
                Some((index, toc))
            } else {
                None
            }
        });
    let (index, toc) = indexes.next()?;
    if indexes.next().is_some() || !bounded_text(&toc.title, MAX_TABLE_OF_CONTENTS_TITLE_CHARS) {
        return None;
    }
    if outline(&section.blocks, 3).as_deref() == Some(&toc.entries) {
        return Some((index, Mode::Outline));
    }
    valid_targets(&section.blocks, &toc.entries).then_some((index, Mode::Manual))
}

pub(super) fn render_styles() -> String {
    let mut output =
        format!("<style:style style:name=\"{TITLE_STYLE}\" style:family=\"paragraph\"/>");
    for (level, name) in ENTRY_STYLES.iter().enumerate() {
        let indent = level * 4;
        output.push_str(&format!(
            "<style:style style:name=\"{name}\" style:family=\"paragraph\">\
             <style:paragraph-properties fo:margin-left=\"{indent}mm\"/></style:style>",
        ));
    }
    output
}

pub(super) fn render(toc: &TableOfContents, mode: Mode, output: &mut String) {
    let title = escape_xml(&toc.title);
    let name = match mode {
        Mode::Outline => OUTLINE_NAME,
        Mode::Manual => MANUAL_NAME,
    };
    output.push_str(&format!(
        "<text:table-of-content text:name=\"{name}\">\
         <text:table-of-content-source text:outline-level=\"3\" text:use-outline-level=\"true\" text:use-index-marks=\"false\" text:use-index-source-styles=\"false\">\
         <text:index-title-template text:style-name=\"{TITLE_STYLE}\">{title}</text:index-title-template>",
    ));
    for (index, style) in ENTRY_STYLES.iter().enumerate() {
        output.push_str(&format!(
            "<text:table-of-content-entry-template text:outline-level=\"{}\" text:style-name=\"{style}\">\
             <text:index-entry-link-start/><text:index-entry-text/><text:index-entry-link-end/>\
             </text:table-of-content-entry-template>",
            index + 1,
        ));
    }
    output.push_str(&format!(
        "</text:table-of-content-source><text:index-body>\
         <text:index-title text:name=\"{name}Title\">\
         <text:p text:style-name=\"{TITLE_STYLE}\">{title}</text:p></text:index-title>",
    ));
    for entry in &toc.entries {
        let style = ENTRY_STYLES[usize::from(entry.level - 1)];
        output.push_str(&format!(
            "<text:p text:style-name=\"{style}\"><text:a xlink:type=\"simple\" xlink:href=\"#{}\">{}\
             </text:a></text:p>",
            escape_xml(&entry.target_bookmark_id),
            escape_xml(&entry.text),
        ));
    }
    output.push_str("</text:index-body></text:table-of-content>");
}

#[derive(Debug)]
pub(super) struct Candidate {
    range: Range<usize>,
    mode: Mode,
    source: Source,
    rows: Vec<Row>,
}

#[derive(Debug)]
struct Source {
    depth: u8,
    title: String,
    title_style: String,
    entry_styles: [String; 3],
}

#[derive(Debug)]
struct Row {
    title: bool,
    style: String,
    link: Option<String>,
}

impl Row {
    fn writer_alias(&self) -> Option<&str> {
        self.link
            .as_deref()?
            .strip_prefix('#')
            .filter(|value| writer_heading_alias(value))
    }
}

#[derive(Debug, Default)]
struct WriterAlias {
    starts: usize,
    ends: usize,
    target: Option<String>,
}

#[derive(Debug, Default)]
struct HeadingRange {
    alias: Option<String>,
    bookmark: Option<String>,
    closed: bool,
    invalid: bool,
}

impl HeadingRange {
    fn marker(&mut self, kind: &[u8], name: &str, requested: bool) {
        match (kind, requested) {
            (b"bookmark", false) if sanitize_bookmark_id(name).as_deref() == Some(name) => {
                self.invalid |= self.bookmark.replace(name.to_owned()).is_some();
            }
            (b"bookmark-start", true) => {
                self.invalid |= self.alias.replace(name.to_owned()).is_some();
            }
            (b"bookmark-end", true) => {
                self.invalid |= self.closed || self.alias.as_deref() != Some(name);
                self.closed = true;
            }
            _ => {}
        }
    }

    fn mark_text(&mut self) {
        // Generated Writer ranges enclose the visible heading text itself.
        self.invalid |= self.alias.is_none() || self.closed;
    }
}

#[derive(Default)]
struct WriterRefresh {
    aliases: BTreeMap<String, WriterAlias>,
    styles: BTreeMap<String, Option<String>>,
}

impl WriterRefresh {
    fn read(content: &str, rows: &[Row]) -> Result<Self, OdtError> {
        let mut result = Self::default();
        let row_styles: BTreeSet<_> = rows.iter().map(|row| row.style.as_str()).collect();
        for alias in rows.iter().filter_map(Row::writer_alias) {
            result.aliases.entry(alias.to_owned()).or_default();
        }
        let mut reader = NsReader::from_str(content);
        let mut depth = 0_usize;
        let mut body_scope = 0_usize;
        let mut automatic_styles = false;
        let mut heading: Option<HeadingRange> = None;
        loop {
            let event = next_event(&mut reader)?;
            match event {
                Event::Start(ref tag) | Event::Empty(ref tag) => {
                    let empty = matches!(event, Event::Empty(_));
                    let resolver = reader.resolver();
                    let (ns, name) = resolver.resolve_element(tag.name());
                    let local = name.as_ref();
                    if !empty && ns == ResolveResult::Bound(OFFICE_NAMESPACE) {
                        let expected: [&[u8]; 3] = [b"document-content", b"body", b"text"];
                        if depth == body_scope && body_scope < 3 && local == expected[body_scope] {
                            body_scope += 1;
                        } else if depth == 1 && body_scope == 1 && local == b"automatic-styles" {
                            automatic_styles = true;
                        }
                    }
                    if automatic_styles
                        && depth == 2
                        && ns == ResolveResult::Bound(STYLE_NAMESPACE)
                        && local == b"style"
                    {
                        if let Some(style) = attribute(tag, resolver, STYLE_NAMESPACE, b"name")?
                            .filter(|value| row_styles.contains(value.as_str()))
                        {
                            let parent = if empty {
                                None
                            } else {
                                writer_row_style(&mut reader, tag)?
                            };
                            let prior = result.styles.insert(style.clone(), parent);
                            if prior.is_some() {
                                result.styles.insert(style, None);
                            }
                            continue;
                        }
                    }
                    if body_scope == 3
                        && depth == 3
                        && !empty
                        && ns == ResolveResult::Bound(TEXT)
                        && local == b"h"
                        && section_is_visible(tag)?
                    {
                        heading = Some(HeadingRange::default());
                    } else if ns == ResolveResult::Bound(TEXT)
                        && matches!(local, b"bookmark" | b"bookmark-start" | b"bookmark-end")
                    {
                        if let Some(bookmark) = attribute(tag, resolver, TEXT, b"name")? {
                            let requested = result.aliases.get_mut(&bookmark);
                            if let Some(alias) = requested {
                                match (local, empty) {
                                    (b"bookmark-start", true) => alias.starts += 1,
                                    (b"bookmark-end", true) => alias.ends += 1,
                                    _ => {
                                        // A point bookmark or malformed duplicate is ambiguous.
                                        alias.starts += 2;
                                    }
                                }
                            }
                            if let Some(heading) = heading.as_mut().filter(|_| depth == 4 && empty)
                            {
                                heading.marker(local, &bookmark, writer_heading_alias(&bookmark));
                            }
                        }
                    }
                    if !empty {
                        depth += 1;
                    }
                }
                Event::End(_) => {
                    depth = depth.saturating_sub(1);
                    body_scope = body_scope.min(depth);
                    if depth == 1 {
                        automatic_styles = false;
                    } else if depth == 3 {
                        if let Some(heading) = heading.take() {
                            if heading.closed && !heading.invalid {
                                if let (Some(alias), Some(bookmark)) =
                                    (heading.alias, heading.bookmark)
                                {
                                    if let Some(binding) = result.aliases.get_mut(&alias) {
                                        binding.target = Some(bookmark);
                                    }
                                }
                            }
                        }
                    }
                }
                Event::Text(text) if !text.iter().all(u8::is_ascii_whitespace) => {
                    if let Some(heading) = heading.as_mut() {
                        heading.mark_text();
                    }
                }
                Event::GeneralRef(_) | Event::CData(_) => {
                    if let Some(heading) = heading.as_mut() {
                        heading.mark_text();
                    }
                }
                Event::Eof => return Ok(result),
                _ => {}
            }
        }
    }

    fn target(&self, alias: &str) -> Option<&str> {
        self.aliases.get(alias).and_then(|binding| {
            (binding.starts == 1 && binding.ends == 1)
                .then_some(binding.target.as_deref())
                .flatten()
        })
    }

    fn keep_visible_links(&self, blocks: &mut [Block], range: Range<usize>, rows: &[Row]) {
        let mut counts: BTreeMap<_, usize> = rows
            .iter()
            .filter_map(|row| self.target(row.writer_alias()?))
            .map(|target| (target, 0))
            .collect();
        count_matching_bookmarks(blocks, &mut counts);
        let headings: BTreeSet<_> = blocks
            .iter()
            .filter_map(|block| {
                let Block::Heading(heading) = block else {
                    return None;
                };
                let bookmark = heading.bookmark_id.as_deref()?;
                let (&target, &count) = counts.get_key_value(bookmark)?;
                (count == 1 && (1..=3).contains(&heading.level)).then_some(target)
            })
            .collect();
        for (block, row) in blocks[range].iter_mut().zip(rows) {
            let Some(target) = row.writer_alias().and_then(|alias| self.target(alias)) else {
                continue;
            };
            if !headings.contains(target) || plain_row(block, None).is_none() {
                continue;
            }
            if let Block::Paragraph(paragraph) = block {
                let href = format!("#{target}");
                for inline in &mut paragraph.inlines {
                    inline.link = Some(href.clone());
                }
            }
        }
    }
}

fn writer_row_style(
    reader: &mut NsReader<&[u8]>,
    tag: &BytesStart<'_>,
) -> Result<Option<String>, OdtError> {
    let resolver = reader.resolver();
    let mut valid = attribute(tag, resolver, STYLE_NAMESPACE, b"family")?.as_deref()
        == Some("paragraph")
        && only_style_attributes(tag, resolver, &[b"name", b"family", b"parent-style-name"])?;
    let parent = attribute(tag, resolver, STYLE_NAMESPACE, b"parent-style-name")?;
    let mut stage = 0;
    let mut in_properties = false;
    loop {
        match next_event(reader)? {
            Event::Start(tag) => {
                let resolver = reader.resolver();
                let (ns, local) = resolver.resolve_element(tag.name());
                if stage == 0
                    && ns == ResolveResult::Bound(STYLE_NAMESPACE)
                    && local.as_ref() == b"paragraph-properties"
                    && only_style_attributes(&tag, resolver, &[])?
                {
                    stage = 1;
                    in_properties = true;
                } else {
                    valid = false;
                    skip(reader, &tag)?;
                }
            }
            Event::Empty(tag) => {
                let resolver = reader.resolver();
                let (ns, local) = resolver.resolve_element(tag.name());
                if stage == 1
                    && ns == ResolveResult::Bound(STYLE_NAMESPACE)
                    && local.as_ref() == b"tab-stops"
                    && only_style_attributes(&tag, resolver, &[])?
                {
                    stage = 2;
                } else {
                    valid = false;
                }
            }
            Event::End(_) if in_properties => {
                valid &= stage == 2;
                stage = 3;
                in_properties = false;
            }
            Event::End(_) => return Ok((valid && stage == 3).then_some(parent).flatten()),
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::Eof => return Err(unexpected_eof()),
            _ => valid = false,
        }
    }
}

fn only_style_attributes(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    allowed: &[&[u8]],
) -> Result<bool, OdtError> {
    for attribute in tag.attributes().with_checks(true) {
        let attribute = attribute.map_err(|error| xml_error("content.xml", error))?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let (ns, local) = resolver.resolve_attribute(attribute.key);
        if ns != ResolveResult::Bound(STYLE_NAMESPACE) || !allowed.contains(&local.as_ref()) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn is_index(start: &BytesStart<'_>, resolver: &NamespaceResolver) -> bool {
    text_name(start, resolver, b"table-of-content")
}

pub(super) fn read(
    reader: &mut NsReader<&[u8]>,
    start: &BytesStart<'_>,
    state: &mut ParseState<'_>,
) -> Result<Option<Candidate>, OdtError> {
    if !section_is_visible(start)? {
        skip(reader, start)?;
        return Ok(None);
    }
    let first = state.blocks.len();
    let mode =
        if attribute(start, reader.resolver(), TEXT, b"name")?.as_deref() == Some(MANUAL_NAME) {
            Mode::Manual
        } else {
            Mode::Outline
        };
    let mut valid = state.contexts.is_empty()
        && state.annotation_ranges.is_empty()
        && attribute(start, reader.resolver(), TEXT, b"protection-key")?.is_none();
    let mut source = None;
    let mut rows = None;
    let mut seen_source = false;
    let mut seen_body = false;
    loop {
        match next_event(reader)? {
            Event::Start(tag) => {
                if text_name(&tag, reader.resolver(), b"table-of-content-source")
                    && !seen_source
                    && !seen_body
                {
                    seen_source = true;
                    source = read_source(reader, &tag)?;
                } else if text_name(&tag, reader.resolver(), b"index-body")
                    && section_is_visible(&tag)?
                {
                    valid &= !seen_body;
                    seen_body = true;
                    state.in_native_toc_body = true;
                    rows = read_body(reader, state)?;
                    state.in_native_toc_body = false;
                } else {
                    valid = false;
                    skip(reader, &tag)?;
                }
            }
            Event::End(_) => break,
            Event::Eof => return Err(unexpected_eof()),
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::Comment(_) => {}
            _ => valid = false,
        }
    }
    let (Some(source), Some(rows)) = (source, rows) else {
        return Ok(None);
    };
    if mode == Mode::Manual {
        valid &= source.depth == 3
            && source.title_style == TITLE_STYLE
            && source
                .entry_styles
                .iter()
                .map(String::as_str)
                .eq(ENTRY_STYLES);
    }
    let end = state.blocks.len();
    Ok((valid && end - first == rows.len()).then_some(Candidate {
        range: first..end,
        mode,
        source,
        rows,
    }))
}

fn read_source(
    reader: &mut NsReader<&[u8]>,
    tag: &BytesStart<'_>,
) -> Result<Option<Source>, OdtError> {
    let resolver = reader.resolver();
    let depth = attribute(tag, resolver, TEXT, b"outline-level")?
        .and_then(|value| value.parse::<u8>().ok());
    let mut valid = depth.is_some_and(|depth| (1..=3).contains(&depth))
        && attribute(tag, resolver, TEXT, b"use-index-marks")?.as_deref() == Some("false")
        && matches!(
            attribute(tag, resolver, TEXT, b"use-index-source-styles")?.as_deref(),
            None | Some("false")
        )
        && matches!(
            attribute(tag, resolver, TEXT, b"use-outline-level")?.as_deref(),
            None | Some("true")
        )
        && matches!(
            attribute(tag, resolver, TEXT, b"index-scope")?.as_deref(),
            None | Some("document")
        );
    let mut title = None;
    let mut templates: [Option<String>; MAX_INDEX_TEMPLATES] = Default::default();
    loop {
        match next_event(reader)? {
            Event::Start(child)
                if text_name(&child, reader.resolver(), b"index-title-template") =>
            {
                let style = attribute(&child, reader.resolver(), TEXT, b"style-name")?;
                let label = read_title(reader)?;
                valid &= title.is_none();
                title = style.zip(label);
            }
            Event::Start(child)
                if text_name(
                    &child,
                    reader.resolver(),
                    b"table-of-content-entry-template",
                ) =>
            {
                let resolver = reader.resolver();
                let level = attribute(&child, resolver, TEXT, b"outline-level")?
                    .and_then(|value| value.parse::<usize>().ok())
                    .filter(|level| (1..=MAX_INDEX_TEMPLATES).contains(level));
                let style = attribute(&child, resolver, TEXT, b"style-name")?
                    .filter(|value| bounded_text(value, 128));
                let Some(level) = level else {
                    valid = false;
                    skip(reader, &child)?;
                    continue;
                };
                // Writer writes its default templates for all higher, inactive levels.
                let active = level <= depth.map_or(0, usize::from);
                if active {
                    valid &= simple_template(reader)? && templates[level - 1].is_none();
                    templates[level - 1] = style;
                } else {
                    skip(reader, &child)?;
                }
            }
            Event::Start(child) => {
                valid = false;
                skip(reader, &child)?;
            }
            Event::End(_) => break,
            Event::Eof => return Err(unexpected_eof()),
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::Comment(_) => {}
            _ => valid = false,
        }
    }
    let (Some(depth), Some((title_style, title))) = (depth, title) else {
        return Ok(None);
    };
    let mut entry_styles: [String; 3] = Default::default();
    if !valid || !bounded_text(&title_style, 128) {
        return Ok(None);
    }
    for index in 0..usize::from(depth) {
        let Some(style) = templates[index].take() else {
            return Ok(None);
        };
        if style == title_style || entry_styles[..index].contains(&style) {
            return Ok(None);
        }
        entry_styles[index] = style;
    }
    Ok(Some(Source {
        depth,
        title,
        title_style,
        entry_styles,
    }))
}

fn read_title(reader: &mut NsReader<&[u8]>) -> Result<Option<String>, OdtError> {
    let mut title = String::new();
    let mut valid = true;
    loop {
        let text = match next_event(reader)? {
            Event::Text(text) => text
                .xml10_content()
                .map_err(|error| xml_error("content.xml", error))?
                .into_owned(),
            Event::CData(text) => text
                .xml10_content()
                .map_err(|error| xml_error("content.xml", error))?
                .into_owned(),
            Event::GeneralRef(reference) => {
                let decoded = reference
                    .xml10_content()
                    .map_err(|error| xml_error("content.xml", error))?;
                let Some(text) = decode_general_ref(&decoded) else {
                    valid = false;
                    continue;
                };
                text
            }
            Event::Start(child) => {
                valid = false;
                skip(reader, &child)?;
                continue;
            }
            Event::End(_) => break,
            Event::Eof => return Err(unexpected_eof()),
            _ => {
                valid = false;
                continue;
            }
        };
        if valid && title.len() + text.len() <= MAX_TABLE_OF_CONTENTS_TITLE_CHARS * 4 {
            title.push_str(&text);
        } else {
            valid = false;
        }
    }
    Ok((valid && bounded_text(&title, MAX_TABLE_OF_CONTENTS_TITLE_CHARS)).then_some(title))
}

fn simple_template(reader: &mut NsReader<&[u8]>) -> Result<bool, OdtError> {
    let tokens: [&[u8]; 3] = [
        b"index-entry-link-start",
        b"index-entry-text",
        b"index-entry-link-end",
    ];
    let mut index = 0;
    let mut valid = true;
    loop {
        match next_event(reader)? {
            Event::Empty(tag) => {
                valid &= tokens
                    .get(index)
                    .is_some_and(|expected| text_name(&tag, reader.resolver(), expected));
                index += 1;
            }
            Event::Start(tag) => {
                valid = false;
                skip(reader, &tag)?;
            }
            Event::End(_) => return Ok(valid && index == tokens.len()),
            Event::Eof => return Err(unexpected_eof()),
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            _ => valid = false,
        }
    }
}

fn read_body(
    reader: &mut NsReader<&[u8]>,
    state: &mut ParseState<'_>,
) -> Result<Option<Vec<Row>>, OdtError> {
    let mut depth = 1;
    let mut in_title = false;
    let mut seen_title = false;
    let mut in_link = false;
    let mut valid = true;
    let mut rows: Vec<Row> = Vec::new();
    loop {
        let event = next_event(reader)?;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let empty = matches!(event, Event::Empty(_));
                let resolver = reader.resolver();
                let row_depth = 1 + usize::from(in_title);
                if !section_is_visible(tag)? {
                    valid = false;
                    if !empty {
                        skip(reader, tag)?;
                    }
                    continue;
                }
                if depth == 1 && text_name(tag, resolver, b"index-title") {
                    valid &= !seen_title && rows.is_empty() && !empty;
                    seen_title = true;
                    in_title = !empty;
                } else {
                    if depth == row_depth
                        && text_name(tag, resolver, b"p")
                        && rows.len() <= MAX_TABLE_OF_CONTENTS_ENTRIES
                    {
                        let style = attribute(tag, resolver, TEXT, b"style-name")?
                            .filter(|value| bounded_text(value, 128));
                        valid &= style.is_some() && !empty;
                        rows.push(Row {
                            title: in_title,
                            style: style.unwrap_or_default(),
                            link: None,
                        });
                    } else if depth == row_depth + 1 && !in_title && text_name(tag, resolver, b"a")
                    {
                        let href = attribute(tag, resolver, XLINK, b"href")?
                            .filter(|value| value.len() <= 1024);
                        if let Some(row) = rows.last_mut() {
                            valid &= row.link.is_none() && href.is_some() && !empty;
                            row.link = href;
                        } else {
                            valid = false;
                        }
                        in_link = !empty;
                    } else if !(depth > row_depth && empty && text_name(tag, resolver, b"s")) {
                        valid = false;
                    } else {
                        valid &= in_title || in_link;
                    }
                    if empty {
                        state.empty(tag, reader.buffer_position(), resolver)?;
                    } else {
                        state.start(tag, reader.buffer_position(), resolver)?;
                    }
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(end) => {
                depth -= 1;
                if depth == 0 {
                    return Ok((valid && seen_title).then_some(rows));
                }
                if depth == 1 && in_title {
                    in_title = false;
                } else {
                    if depth == 2 {
                        in_link = false;
                    }
                    state.end(end.name().as_ref())?;
                }
            }
            Event::Text(text) => {
                let value = text
                    .xml10_content()
                    .map_err(|error| xml_error("content.xml", error))?;
                valid &= state.active_text.is_none() || in_title || in_link || value.is_empty();
                state.text(&value);
            }
            Event::CData(text) => {
                let value = text
                    .xml10_content()
                    .map_err(|error| xml_error("content.xml", error))?;
                valid &= state.active_text.is_none() || in_title || in_link || value.is_empty();
                state.text(&value);
            }
            Event::GeneralRef(reference) => {
                let decoded = reference
                    .xml10_content()
                    .map_err(|error| xml_error("content.xml", error))?;
                if let Some(value) = decode_general_ref(&decoded) {
                    valid &= state.active_text.is_none() || in_title || in_link || value.is_empty();
                    state.text(&value);
                } else {
                    valid = false;
                }
            }
            Event::Eof => return Err(unexpected_eof()),
            _ => {}
        }
    }
}

impl Candidate {
    pub(super) fn promote(self, blocks: &mut Vec<Block>, content: &str) -> Result<bool, OdtError> {
        if blocks
            .iter()
            .any(|block| matches!(block, Block::TableOfContents(_)))
        {
            return Ok(false);
        }
        let rows = self.rows.get(1..).unwrap_or_default();
        let has_writer_aliases = rows.iter().any(|row| row.writer_alias().is_some());
        let refreshed = if has_writer_aliases {
            Some(WriterRefresh::read(content, rows)?)
        } else {
            None
        };
        let entries = self
            .visible_entries(blocks, refreshed.as_ref())
            .filter(|entries| match (self.mode, has_writer_aliases) {
                (Mode::Manual, false) => valid_targets(blocks, entries),
                _ => outline(blocks, self.source.depth).as_deref() == Some(entries.as_slice()),
            });
        let Some(entries) = entries else {
            if let Some(refreshed) = refreshed {
                if self.range.start < self.range.end {
                    refreshed.keep_visible_links(
                        blocks,
                        self.range.start + 1..self.range.end,
                        rows,
                    );
                }
            }
            return Ok(false);
        };
        blocks.splice(
            self.range,
            [Block::TableOfContents(TableOfContents {
                title: self.source.title,
                entries,
            })],
        );
        Ok(true)
    }

    fn visible_entries(
        &self,
        blocks: &[Block],
        refreshed: Option<&WriterRefresh>,
    ) -> Option<Vec<TableOfContentsEntry>> {
        let visible = blocks.get(self.range.clone())?;
        let (title, rows) = visible.split_first()?;
        let (title_role, row_roles) = self.rows.split_first()?;
        if !title_role.title
            || title_role.style != self.source.title_style
            || plain_row(title, None).as_deref() != Some(&self.source.title)
            || rows.len() != row_roles.len()
        {
            return None;
        }
        rows.iter()
            .zip(row_roles)
            .map(|(row, role)| {
                if role.title {
                    return None;
                }
                let href = role.link.as_deref()?;
                let (target_bookmark_id, row_style, link) = if let Some(refreshed) = refreshed {
                    let target = refreshed.target(role.writer_alias()?)?.to_owned();
                    let style = match refreshed.styles.get(&role.style) {
                        Some(parent) => parent.as_deref()?,
                        None => &role.style,
                    };
                    (target, style, None)
                } else {
                    let id = href.strip_prefix('#')?;
                    let bookmark =
                        sanitize_bookmark_id(id).filter(|normalized| normalized == id)?;
                    (bookmark, role.style.as_str(), Some(href))
                };
                let level = self.source.entry_styles[..usize::from(self.source.depth)]
                    .iter()
                    .position(|style| style == row_style)? as u8
                    + 1;
                let text = plain_row(row, link)?;
                bounded_text(&text, MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS).then_some(
                    TableOfContentsEntry {
                        level,
                        text,
                        target_bookmark_id,
                    },
                )
            })
            .collect()
    }
}

fn plain_row(block: &Block, link: Option<&str>) -> Option<String> {
    let Block::Paragraph(paragraph) = block else {
        return None;
    };
    let simple = paragraph.bookmark_id.is_none()
        && paragraph.inlines.iter().all(|inline| {
            inline.link.as_deref() == link
                && inline.marks.is_empty()
                && inline.style == Default::default()
                && inline.comment_ids.is_empty()
                && inline.note_reference.is_none()
                && inline.field.is_none()
                && inline.tracked_change.is_none()
        });
    simple.then(|| {
        paragraph
            .inlines
            .iter()
            .map(|inline| inline.text.as_str())
            .collect()
    })
}

fn outline(blocks: &[Block], depth: u8) -> Option<Vec<TableOfContentsEntry>> {
    let mut entries = Vec::new();
    for block in blocks {
        let Block::Heading(Heading {
            bookmark_id,
            level,
            inlines,
        }) = block
        else {
            continue;
        };
        if !(1..=depth).contains(level) {
            continue;
        }
        let text: String = inlines.iter().map(|inline| inline.text.as_str()).collect();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if entries.len() == MAX_TABLE_OF_CONTENTS_ENTRIES
            || !bounded_text(text, MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS)
            || inlines.iter().any(|inline| {
                inline.field.is_some()
                    || inline.note_reference.is_some()
                    || inline
                        .tracked_change
                        .as_ref()
                        .is_some_and(|change| change.kind != TrackedChangeKind::Insertion)
            })
        {
            return None;
        }
        entries.push(TableOfContentsEntry {
            level: *level,
            text: text.to_string(),
            target_bookmark_id: sanitize_bookmark_id(bookmark_id.as_deref()?)?,
        });
    }
    valid_targets(blocks, &entries).then_some(entries)
}

fn valid_targets(blocks: &[Block], entries: &[TableOfContentsEntry]) -> bool {
    if entries.is_empty()
        || entries.len() > MAX_TABLE_OF_CONTENTS_ENTRIES
        || entries.iter().any(|entry| {
            !(1..=3).contains(&entry.level)
                || !bounded_text(&entry.text, MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS)
                || sanitize_bookmark_id(&entry.target_bookmark_id).as_deref()
                    != Some(&entry.target_bookmark_id)
        })
    {
        return false;
    }
    let mut targets: BTreeMap<_, usize> = entries
        .iter()
        .map(|entry| (entry.target_bookmark_id.as_str(), 0))
        .collect();
    if targets.len() != entries.len() {
        return false;
    }
    count_matching_bookmarks(blocks, &mut targets);
    if targets.values().any(|&count| count != 1) {
        return false;
    }
    for block in blocks {
        if let Block::Heading(Heading {
            bookmark_id: Some(bookmark),
            level,
            ..
        }) = block
        {
            if (1..=3).contains(level) {
                targets.remove(bookmark.as_str());
            }
        }
    }
    targets.is_empty()
}

fn count_matching_bookmarks(blocks: &[Block], targets: &mut BTreeMap<&str, usize>) {
    for block in blocks {
        let bookmark = match block {
            Block::Paragraph(paragraph) => paragraph.bookmark_id.as_deref(),
            Block::Heading(heading) => heading.bookmark_id.as_deref(),
            Block::List(list) => {
                for item in &list.items {
                    count_matching_bookmarks(&item.blocks, targets);
                }
                None
            }
            Block::Table(table) => {
                for cell in table.rows.iter().flat_map(|row| &row.cells) {
                    count_matching_bookmarks(&cell.blocks, targets);
                }
                None
            }
            _ => None,
        };
        if let Some(count) = bookmark
            .and_then(sanitize_bookmark_id)
            .as_deref()
            .and_then(|bookmark| targets.get_mut(bookmark))
        {
            *count += 1;
        }
    }
}

fn bounded_text(text: &str, max_chars: usize) -> bool {
    !text.is_empty()
        && text.trim() == text
        && text.chars().count() <= max_chars
        && !text.chars().any(char::is_control)
}

fn text_name(start: &BytesStart<'_>, resolver: &NamespaceResolver, name: &[u8]) -> bool {
    let (namespace, local) = resolver.resolve_element(start.name());
    namespace == ResolveResult::Bound(TEXT) && local.as_ref() == name
}

fn attribute(
    start: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    namespace: Namespace<'_>,
    name: &[u8],
) -> Result<Option<String>, OdtError> {
    let mut value = None;
    for attribute in start.attributes().with_checks(true) {
        let attribute = attribute.map_err(|error| xml_error("content.xml", error))?;
        let (actual, local) = resolver.resolve_attribute(attribute.key);
        if actual == ResolveResult::Bound(namespace) && local.as_ref() == name {
            if value.is_some() {
                return Err(xml_error("content.xml", "duplicate index attribute"));
            }
            value = Some(
                attribute
                    .decoded_and_normalized_value(XmlVersion::Implicit1_0, start.decoder())
                    .map_err(|error| xml_error("content.xml", error))?
                    .into_owned(),
            );
        }
    }
    Ok(value)
}

fn next_event<'xml>(reader: &mut NsReader<&'xml [u8]>) -> Result<Event<'xml>, OdtError> {
    reader
        .read_event()
        .map_err(|error| xml_error("content.xml", error))
}

fn skip(reader: &mut NsReader<&[u8]>, tag: &BytesStart<'_>) -> Result<(), OdtError> {
    reader
        .read_to_end(tag.name())
        .map_err(|error| xml_error("content.xml", error))?;
    Ok(())
}

fn unexpected_eof() -> OdtError {
    xml_error("content.xml", "incomplete table of contents")
}
