use std::{cmp::Reverse, collections::BTreeMap};

use quick_xml::{
    events::{BytesStart, Event},
    name::{Namespace, NamespaceResolver, ResolveResult},
    NsReader,
};
use word_core::{
    sanitize_table_column_widths, MAX_TABLE_WIDTH_COLUMNS, TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE,
};

use super::{style_xml_attribute, xml_error, OdtError, OFFICE_NAMESPACE, STYLE_NAMESPACE};

const TABLE_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:table:1.0");

#[derive(Clone, Copy, Debug)]
enum ColumnWidth {
    Relative(u64),
    Absolute(u64),
}

#[derive(Debug)]
pub(super) struct ColumnStyles(BTreeMap<String, Option<ColumnWidth>>);

impl ColumnStyles {
    pub(super) fn read(content: &str, styles: &str) -> Result<Self, OdtError> {
        let mut definitions = scan_styles(styles, "styles.xml")?;
        // Content-local automatic styles take precedence over shared definitions.
        definitions.extend(scan_styles(content, "content.xml")?);
        Ok(Self(definitions))
    }
}

pub(super) fn is_neutral_table_properties(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
) -> Result<bool, OdtError> {
    // Writer's default alignment matches the full text width of native tables.
    Ok(
        resolver.resolve_element(tag.name()).0 == ResolveResult::Bound(STYLE_NAMESPACE)
            && tag.attributes().count() == 1
            && style_xml_attribute(tag, resolver, TABLE_NAMESPACE, b"align")?.as_deref()
                == Some("margins"),
    )
}

fn scan_styles(xml: &str, part: &str) -> Result<BTreeMap<String, Option<ColumnWidth>>, OdtError> {
    let mut definitions = BTreeMap::new();
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0;
    let mut in_styles = false;
    let mut active_name = None;
    let mut width = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|error| xml_error(part, error))?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let resolver = reader.resolver();
                let (namespace, local) = resolver.resolve_element(tag.name());
                match depth {
                    1 => {
                        in_styles = namespace == ResolveResult::Bound(OFFICE_NAMESPACE)
                            && matches!(local.as_ref(), b"styles" | b"automatic-styles");
                    }
                    2 if in_styles
                        && namespace == ResolveResult::Bound(STYLE_NAMESPACE)
                        && local.as_ref() == b"style"
                        && style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"family")?
                            .as_deref()
                            == Some("table-column") =>
                    {
                        active_name = style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"name")?;
                        if matches!(event, Event::Empty(_)) {
                            store_width(&mut definitions, active_name.take(), None);
                        }
                    }
                    3 if active_name.is_some()
                        && namespace == ResolveResult::Bound(STYLE_NAMESPACE)
                        && local.as_ref() == b"table-column-properties" =>
                    {
                        // An additional property block makes this definition ambiguous.
                        width = Some(match width {
                            Some(_) => None,
                            None => read_width(tag, resolver)?,
                        });
                    }
                    _ => {}
                }
                depth += usize::from(matches!(event, Event::Start(_)));
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 2 {
                    store_width(&mut definitions, active_name.take(), width.take().flatten());
                }
            }
            Event::Eof => return Ok(definitions),
            _ => {}
        }
    }
}

fn store_width(
    definitions: &mut BTreeMap<String, Option<ColumnWidth>>,
    name: Option<String>,
    width: Option<ColumnWidth>,
) {
    if let Some(name) = name {
        definitions
            .entry(name)
            .and_modify(|defined| *defined = None)
            .or_insert(width);
    }
}

fn read_width(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
) -> Result<Option<ColumnWidth>, OdtError> {
    let property = |name| style_xml_attribute(tag, resolver, STYLE_NAMESPACE, name);
    if !matches!(
        property(b"use-optimal-column-width")?.as_deref(),
        None | Some("false" | "0")
    ) {
        return Ok(None);
    }
    if let Some(relative) = property(b"rel-column-width")? {
        let width = relative
            .trim()
            .strip_suffix('*')
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value > 0);
        return Ok(width.map(ColumnWidth::Relative));
    }
    Ok(property(b"column-width")?
        .as_deref()
        .and_then(absolute_width)
        .map(ColumnWidth::Absolute))
}

fn absolute_width(value: &str) -> Option<u64> {
    // ODF physical lengths converted to nanometres for common units.
    let value = value.trim();
    let (value, factor) = [
        ("mm", 1_000_000.0),
        ("cm", 10_000_000.0),
        ("in", 25_400_000.0),
        ("pt", 25_400_000.0 / 72.0),
        ("pc", 25_400_000.0 / 6.0),
    ]
    .into_iter()
    .find_map(|(unit, factor)| value.strip_suffix(unit).map(|value| (value, factor)))?;
    if value.len() > 24
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return None;
    }
    let width = (value.parse::<f64>().ok()? * factor).round();
    (width > 0.0 && width < u64::MAX as f64).then_some(width as u64)
}

#[derive(Debug, Default)]
pub(super) struct ColumnDeclarations {
    widths: Vec<ColumnWidth>,
    styled: bool,
    invalid: bool,
    complex: bool,
}

impl ColumnDeclarations {
    pub(super) fn record(
        &mut self,
        styles: &ColumnStyles,
        style_name: Option<&str>,
        repeated: Option<&str>,
    ) {
        self.styled |= style_name.is_some();
        let repeat = repeated.unwrap_or("1").trim().parse::<usize>().ok();
        let width = style_name.and_then(|name| styles.0.get(name).copied().flatten());
        match (width, repeat) {
            (Some(width), Some(count))
                if count > 0 && count <= MAX_TABLE_WIDTH_COLUMNS - self.widths.len() =>
            {
                self.widths.extend(std::iter::repeat_n(width, count));
            }
            _ => self.invalid = true,
        }
    }

    pub(super) fn set_complex(&mut self) {
        self.complex = true;
    }

    pub(super) fn has_styled_columns(&self) -> bool {
        self.styled
    }

    pub(super) fn allows_legacy_metadata(&self) -> bool {
        !self.styled && !self.complex
    }

    pub(super) fn normalized_widths(&self, columns: usize) -> Option<Vec<u16>> {
        if self.invalid || self.complex || self.widths.len() != columns {
            return None;
        }
        let relative = matches!(self.widths.first()?, ColumnWidth::Relative(_));
        let values = self
            .widths
            .iter()
            .map(|column| match column {
                ColumnWidth::Relative(value) if relative => Some(u128::from(*value)),
                ColumnWidth::Absolute(value) if !relative => Some(u128::from(*value)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let total: u128 = values.iter().sum();
        let target = TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE;
        let scaled: Vec<_> = values
            .iter()
            .map(|width| width * u128::from(target))
            .collect();
        let mut widths: Vec<_> = scaled.iter().map(|width| (width / total) as u16).collect();
        // Give the remaining per-mille units to the largest remainders.
        let remainder = target - widths.iter().sum::<u16>();
        let mut indexes: Vec<_> = (0..columns).collect();
        indexes.sort_by_key(|index| (Reverse(scaled[*index] % total), *index));
        for index in indexes.into_iter().take(usize::from(remainder)) {
            widths[index] += 1;
        }
        sanitize_table_column_widths(&widths, columns)
    }
}
