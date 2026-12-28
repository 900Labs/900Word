use super::{
    style_xml_attribute, xml_error, OdtError, OFFICE_NAMESPACE, STYLE_NAMESPACE,
    WRITER_EXTENSION_NAMESPACE,
};
use quick_xml::{
    events::{BytesStart, Event},
    name::{Namespace, NamespaceResolver, ResolveResult},
    NsReader,
};
use std::collections::{btree_map::Entry, BTreeMap};
use word_core::InlineStyle;

const FO_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0");
const MAX_STYLES: usize = 256;

#[derive(Debug, Default)]
pub(super) struct TextStyle {
    pub bold: bool,
    pub inline: InlineStyle,
}

#[derive(Debug, Default)]
pub(super) struct TextStyles {
    styles: BTreeMap<u32, Option<TextStyle>>,
    unsupported: bool,
}

impl TextStyles {
    pub(super) fn read(content: &str, styles: &str) -> Result<Self, OdtError> {
        let mut result = Self::default();
        result.collect(styles, "styles.xml")?;
        if !result.unsupported {
            result.collect(content, "content.xml")?;
        }
        Ok(result)
    }

    pub(super) fn get(&self, name: &str) -> Option<&TextStyle> {
        if self.unsupported {
            return None;
        }
        self.styles.get(&writer_text_style_id(name)?)?.as_ref()
    }

    fn collect(&mut self, xml: &str, part: &str) -> Result<(), OdtError> {
        if xml.is_empty() {
            return Ok(());
        }
        let mut reader = NsReader::from_str(xml);
        let mut depth = 0_usize;
        let mut style_container = false;
        let mut automatic_content_styles = false;
        loop {
            let event = reader
                .read_event()
                .map_err(|error| xml_error(part, error))?;
            match event {
                Event::Start(ref tag) | Event::Empty(ref tag) => {
                    let resolver = reader.resolver();
                    let (ns, name) = resolver.resolve_element(tag.name());
                    let start = matches!(event, Event::Start(_));
                    if depth == 1 {
                        if ns == ResolveResult::Bound(OFFICE_NAMESPACE)
                            && matches!(name.as_ref(), b"body" | b"master-styles")
                        {
                            return Ok(());
                        }
                        style_container = start
                            && ns == ResolveResult::Bound(OFFICE_NAMESPACE)
                            && matches!(name.as_ref(), b"styles" | b"automatic-styles");
                        automatic_content_styles = style_container
                            && name.as_ref() == b"automatic-styles"
                            && part == "content.xml";
                    }
                    if depth == 2
                        && style_container
                        && ns == ResolveResult::Bound(STYLE_NAMESPACE)
                        && matches!(name.as_ref(), b"style" | b"default-style")
                        && style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"family")?
                            .as_deref()
                            == Some("text")
                    {
                        if name.as_ref() == b"default-style" {
                            // Character defaults can override the meaning of omitted
                            // properties. Keep those documents on the original fallback.
                            self.unsupported = true;
                            return Ok(());
                        }
                        let style_name =
                            style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"name")?;
                        if let Some(id) = style_name.as_deref().and_then(writer_text_style_id) {
                            if self.styles.len() >= MAX_STYLES {
                                self.unsupported = true;
                                return Ok(());
                            }
                            let supported = start
                                && automatic_content_styles
                                && simple_style_attributes(tag, resolver, part)?;
                            let style = if supported {
                                read_definition(&mut reader, part)?
                            } else {
                                if start {
                                    reader
                                        .read_to_end(tag.name())
                                        .map_err(|error| xml_error(part, error))?;
                                }
                                None
                            };
                            match self.styles.entry(id) {
                                Entry::Vacant(entry) => {
                                    entry.insert(style);
                                }
                                Entry::Occupied(mut entry) => {
                                    entry.insert(None);
                                }
                            }
                            continue;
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
}

pub(super) fn writer_text_style_id(name: &str) -> Option<u32> {
    let digits = name.strip_prefix('T')?;
    if digits.len() > 6
        || (digits.len() > 1 && digits.starts_with('0'))
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    digits.parse().ok()
}

fn simple_style_attributes(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    part: &str,
) -> Result<bool, OdtError> {
    for attribute in tag.attributes().with_checks(true) {
        let attribute = attribute.map_err(|error| xml_error(part, error))?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let (ns, name) = resolver.resolve_attribute(attribute.key);
        if ns != ResolveResult::Bound(STYLE_NAMESPACE)
            || !matches!(name.as_ref(), b"name" | b"family")
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn read_definition(
    reader: &mut NsReader<&[u8]>,
    part: &str,
) -> Result<Option<TextStyle>, OdtError> {
    let mut definition = None;
    let mut valid = true;
    loop {
        let event = reader
            .read_event()
            .map_err(|error| xml_error(part, error))?;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let resolver = reader.resolver();
                let (ns, name) = resolver.resolve_element(tag.name());
                if definition.is_none()
                    && ns == ResolveResult::Bound(STYLE_NAMESPACE)
                    && name.as_ref() == b"text-properties"
                {
                    definition = read_properties(tag, resolver, part)?;
                    valid &= definition.is_some();
                } else {
                    valid = false;
                }
                if matches!(event, Event::Start(_)) {
                    let text = reader
                        .read_text(tag.name())
                        .map_err(|error| xml_error(part, error))?;
                    valid &= text.iter().all(u8::is_ascii_whitespace);
                }
            }
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::End(_) | Event::Eof => return Ok(if valid { definition } else { None }),
            _ => valid = false,
        }
    }
}

fn read_properties(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    part: &str,
) -> Result<Option<TextStyle>, OdtError> {
    let mut style = TextStyle::default();
    let mut opacity = false;
    let mut shading = false;
    for attribute in tag.attributes().with_checks(true) {
        let attribute = attribute.map_err(|error| xml_error(part, error))?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let (ns, name) = resolver.resolve_attribute(attribute.key);
        let raw = attribute.value.as_ref();
        match (ns, name.as_ref(), raw) {
            (ResolveResult::Bound(FO_NAMESPACE), b"font-weight", b"bold") if !style.bold => {
                style.bold = true
            }
            (ResolveResult::Bound(FO_NAMESPACE), b"color", _)
                if style.inline.text_color.is_none() =>
            {
                style.inline.text_color = hex_color(raw);
                if style.inline.text_color.is_none() {
                    return Ok(None);
                }
            }
            (ResolveResult::Bound(FO_NAMESPACE), b"background-color", _)
                if style.inline.highlight_color.is_none() =>
            {
                style.inline.highlight_color = hex_color(raw);
                if style.inline.highlight_color.is_none() {
                    return Ok(None);
                }
            }
            (ResolveResult::Bound(WRITER_EXTENSION_NAMESPACE), b"opacity", b"100%") if !opacity => {
                opacity = true
            }
            (ResolveResult::Bound(WRITER_EXTENSION_NAMESPACE), b"char-shading-value", b"0")
                if !shading =>
            {
                shading = true
            }
            _ => return Ok(None),
        }
    }
    let valid = (!opacity || style.inline.text_color.is_some())
        && (!shading || style.inline.highlight_color.is_some())
        && (style.bold || !style.inline.is_default());
    Ok(valid.then_some(style))
}

fn hex_color(raw: &[u8]) -> Option<String> {
    let digits = raw.strip_prefix(b"#")?;
    if digits.len() != 6 || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    Some(std::str::from_utf8(raw).ok()?.to_ascii_lowercase())
}
