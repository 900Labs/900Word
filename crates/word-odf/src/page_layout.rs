//! Writer keeps the active layout in styles.xml. Native documents also have
//! a content.xml copy, which remains the fallback for older files.
use super::{style_xml_attribute, xml_error, OdtError, OFFICE_NAMESPACE, STYLE_NAMESPACE};
use quick_xml::{
    events::BytesStart,
    events::Event,
    name::{Namespace, NamespaceResolver, ResolveResult},
    NsReader,
};
use word_core::{Document, DocumentWarning, PageSetup};

const FO_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0");

pub(super) fn restore_master_layout(
    styles: &str,
    name: &str,
    doc: &mut Document,
) -> Result<(), OdtError> {
    let Some(section) = doc.sections.first_mut() else {
        return Ok(());
    };
    if let Some(page) = find_layout(styles, name, &section.page)? {
        section.page = page;
    } else if !doc
        .warnings
        .iter()
        .any(|w| w.code == "odt_invalid_page_layout")
    {
        doc.warnings.push(DocumentWarning {
            code: "odt_invalid_page_layout".into(),
            message: "Missing, ambiguous or unsupported ODT page layout was ignored".into(),
        });
    }
    Ok(())
}

// Look up only the referenced layout rather than retaining all unused styles.
fn find_layout(styles: &str, name: &str, base: &PageSetup) -> Result<Option<PageSetup>, OdtError> {
    let mut reader = NsReader::from_str(styles);
    let mut depth = 0;
    let mut in_styles = false;
    let mut active = false;
    let mut seen = false;
    let mut found = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| xml_error("styles.xml", e))?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let resolver = reader.resolver();
                let (namespace, local) = resolver.resolve_element(tag.name());
                match depth {
                    1 => {
                        in_styles = namespace == ResolveResult::Bound(OFFICE_NAMESPACE)
                            && local.as_ref() == b"automatic-styles"
                    }
                    2 if in_styles => {
                        active = namespace == ResolveResult::Bound(STYLE_NAMESPACE)
                            && local.as_ref() == b"page-layout"
                            && style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"name")?
                                .as_deref()
                                == Some(name);
                        if active && seen {
                            return Ok(None);
                        }
                        seen |= active;
                    }
                    3 if in_styles
                        && active
                        && namespace == ResolveResult::Bound(STYLE_NAMESPACE)
                        && local.as_ref() == b"page-layout-properties" =>
                    {
                        if found.is_some() {
                            return Ok(None);
                        }
                        let Some(page) = read_geometry(tag, resolver, base)? else {
                            return Ok(None);
                        };
                        found = Some(page);
                    }
                    _ => {}
                }
                depth += i32::from(matches!(event, Event::Start(_)));
            }
            Event::End(_) => depth -= 1,
            Event::Eof => return Ok(found),
            _ => {}
        }
    }
}

fn read_geometry(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
    base: &PageSetup,
) -> Result<Option<PageSetup>, OdtError> {
    let mut page = base.clone();
    if let Some(margin) = style_xml_attribute(tag, resolver, FO_NAMESPACE, b"margin")? {
        let Some(mm) = millimetres(&margin) else {
            return Ok(None);
        };
        page.margin_top_mm = mm;
        page.margin_bottom_mm = mm;
        page.margin_right_mm = mm;
        page.margin_left_mm = mm;
    }
    for (attr, target) in [
        ("page-width", &mut page.width_mm),
        ("page-height", &mut page.height_mm),
        ("margin-left", &mut page.margin_left_mm),
        ("margin-right", &mut page.margin_right_mm),
        ("margin-top", &mut page.margin_top_mm),
        ("margin-bottom", &mut page.margin_bottom_mm),
    ] {
        if let Some(value) = style_xml_attribute(tag, resolver, FO_NAMESPACE, attr.as_bytes())? {
            let Some(mm) = millimetres(&value) else {
                return Ok(None);
            };
            *target = mm;
        }
    }
    Ok(page.validate().is_ok().then_some(page))
}

pub(super) fn millimetres(length: &str) -> Option<u16> {
    let length = length.trim();
    let (value, factor) = [("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("pt", 25.4 / 72.0)]
        .iter()
        .find_map(|(unit, factor)| length.strip_suffix(unit).map(|v| (v, factor)))?;
    if value.is_empty()
        || value.len() > 24
        || !value.bytes().all(|c| c.is_ascii_digit() || c == b'.')
    {
        return None;
    }
    let mm = (value.parse::<f64>().ok()? * factor).round();
    (0.0..=500.0).contains(&mm).then_some(mm as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style_file(layouts: &str) -> String {
        format!(
            r#"<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
            xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><office:automatic-styles>
            <style:page-layout style:name="unused"><style:page-layout-properties fo:page-width="360mm"/></style:page-layout>
            {layouts}</office:automatic-styles>
            <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="Mpm1"/>
            <style:master-page style:name="Other" style:page-layout-name="unused"/></office:master-styles>
            </office:document-styles>"#
        )
    }

    #[test]
    fn resolves_writer_layout_by_name_and_rounds_fractional_lengths() {
        let styles = style_file(
            r#"<style:page-layout style:name="Mpm1">
            <style:page-layout-properties fo:page-width="7.0866in" fo:page-height="9.4488in"
                fo:margin="2cm" fo:margin-right="16mm" fo:margin-left="51pt"><style:footnote-sep/></style:page-layout-properties>
            </style:page-layout>"#,
        );
        let styles = styles
            .replace("xmlns:fo=", "xmlns:measure=")
            .replace("fo:", "measure:");
        let mut doc = Document::new_untitled();
        restore_master_layout(&styles, "Mpm1", &mut doc).unwrap();
        assert_eq!(
            doc.sections[0].page,
            PageSetup {
                width_mm: 180,
                height_mm: 240,
                margin_left_mm: 18,
                margin_top_mm: 20,
                margin_bottom_mm: 20,
                margin_right_mm: 16,
            }
        );
        assert!(doc.warnings.is_empty());
    }

    #[test]
    fn ambiguous_or_out_of_range_layouts_preserve_the_fallback_and_warn() {
        let layout = r#"<style:page-layout style:name="Mpm1"><style:page-layout-properties fo:page-width="150mm" fo:margin-right="15mm"/></style:page-layout>"#;
        let bad_lengths = [
            "-3mm",
            "20%",
            "NaNin",
            "101mm",
            "1e2cm",
            "7.0.2in",
            "999999999999in",
        ]
        .map(|value| layout.replace("15mm", value));
        let duplicate = layout.replace(
            "</style:page-layout>",
            "<style:page-layout-properties/></style:page-layout>",
        );
        for layouts in bad_lengths
            .into_iter()
            .chain([duplicate, layout.repeat(2), String::new()])
        {
            let mut doc = Document::new_untitled();
            let original = doc.sections[0].page.clone();
            restore_master_layout(&style_file(&layouts), "Mpm1", &mut doc).unwrap();
            assert_eq!(doc.sections[0].page, original);
            assert_eq!(doc.warnings[0].code, "odt_invalid_page_layout");
        }
    }
}
