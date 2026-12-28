use super::{
    style_xml_attribute, xml_error, OdtError, DRAW_NAMESPACE, OFFICE_NAMESPACE, STYLE_NAMESPACE,
};
use quick_xml::{
    events::{BytesStart, Event},
    name::{Namespace, NamespaceResolver, ResolveResult},
    NsReader,
};
use std::collections::{btree_map::Entry, BTreeMap};
use word_core::{scaled_image_extents_emu, ImageAlignment};

const FO_NAMESPACE: Namespace<'static> =
    Namespace(b"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0");
const MAX_STYLES: usize = 1024;
const MAX_STYLE_NAME: usize = 128;
const MAX_PARENT_STYLES: usize = 16;
const EMU_PER_PERCENT: f64 = 9_144.0;
const MAX_WRITER_ROUNDING_EMU: f64 = 360.0;

pub(super) const CAPTION_STYLES: [(ImageAlignment, &str, Option<&str>); 4] = [
    (ImageAlignment::Inline, "Word900ImageCaption", None),
    (
        ImageAlignment::Left,
        "Word900ImageCaptionLeft",
        Some("left"),
    ),
    (
        ImageAlignment::Center,
        "Word900ImageCaptionCenter",
        Some("center"),
    ),
    (
        ImageAlignment::Right,
        "Word900ImageCaptionRight",
        Some("right"),
    ),
];

#[derive(Debug, Default)]
struct ImageStyle {
    common: bool,
    parent: Option<String>,
    alignment: Option<Option<ImageAlignment>>,
    transforms_image: bool,
    properties_seen: bool,
}

#[derive(Debug, Default)]
pub(super) struct ImageStyles {
    paragraphs: BTreeMap<String, Option<ImageStyle>>,
    graphics: BTreeMap<String, Option<ImageStyle>>,
    overflow: bool,
}

impl ImageStyles {
    pub(super) fn collect(&mut self, xml: &str, part: &str) -> Result<(), OdtError> {
        let mut reader = NsReader::from_str(xml);
        let mut depth = 0;
        let mut container = None;
        let mut active = None;
        loop {
            let event = reader
                .read_event()
                .map_err(|error| xml_error(part, error))?;
            match event {
                Event::Start(ref tag) | Event::Empty(ref tag) => {
                    let resolver = reader.resolver();
                    let (ns, local) = resolver.resolve_element(tag.name());
                    let start = matches!(event, Event::Start(_));
                    if depth == 1 {
                        container = if ns == ResolveResult::Bound(OFFICE_NAMESPACE) {
                            match local.as_ref() {
                                b"body" | b"master-styles" => return Ok(()),
                                b"styles" if start => Some(true),
                                b"automatic-styles" if start => Some(false),
                                _ => None,
                            }
                        } else {
                            None
                        };
                    }
                    if depth == 2
                        && ns == ResolveResult::Bound(STYLE_NAMESPACE)
                        && local.as_ref() == b"style"
                    {
                        if let Some(common) = container {
                            let name =
                                style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"name")?;
                            let family =
                                style_xml_attribute(tag, resolver, STYLE_NAMESPACE, b"family")?;
                            if let Some(name) =
                                name.filter(|name| !name.is_empty() && name.len() <= MAX_STYLE_NAME)
                            {
                                let is_paragraph = family.as_deref() == Some("paragraph");
                                if is_paragraph || family.as_deref() == Some("graphic") {
                                    if self.paragraphs.len() + self.graphics.len() >= MAX_STYLES {
                                        self.overflow = true;
                                        return Ok(());
                                    }
                                    let parent = style_xml_attribute(
                                        tag,
                                        resolver,
                                        STYLE_NAMESPACE,
                                        b"parent-style-name",
                                    )?;
                                    let style = ImageStyle {
                                        common,
                                        parent,
                                        ..ImageStyle::default()
                                    };
                                    let index = if is_paragraph {
                                        &mut self.paragraphs
                                    } else {
                                        &mut self.graphics
                                    };
                                    match index.entry(name.clone()) {
                                        Entry::Occupied(mut entry) => {
                                            entry.insert(None);
                                        }
                                        Entry::Vacant(entry) => {
                                            entry.insert(Some(style));
                                        }
                                    }
                                    if start {
                                        active = Some((name, is_paragraph));
                                    }
                                }
                            }
                        }
                    }
                    if depth == 3 && ns == ResolveResult::Bound(STYLE_NAMESPACE) {
                        if let Some((name, is_paragraph)) = &active {
                            let index = if *is_paragraph {
                                &mut self.paragraphs
                            } else {
                                &mut self.graphics
                            };
                            if let Some(style) = index.get_mut(name).and_then(Option::as_mut) {
                                if *is_paragraph && local.as_ref() == b"paragraph-properties" {
                                    let value = style_xml_attribute(
                                        tag,
                                        resolver,
                                        FO_NAMESPACE,
                                        b"text-align",
                                    )?;
                                    let alignment = value.as_deref().map(|value| match value {
                                        "left" => Some(ImageAlignment::Left),
                                        "center" => Some(ImageAlignment::Center),
                                        "right" => Some(ImageAlignment::Right),
                                        _ => None,
                                    });
                                    style.alignment = if style.properties_seen {
                                        Some(None)
                                    } else {
                                        alignment
                                    };
                                    style.properties_seen = true;
                                } else if !is_paragraph && local.as_ref() == b"graphic-properties" {
                                    let clip =
                                        style_xml_attribute(tag, resolver, FO_NAMESPACE, b"clip")?;
                                    let mirror = style_xml_attribute(
                                        tag,
                                        resolver,
                                        STYLE_NAMESPACE,
                                        b"mirror",
                                    )?;
                                    style.transforms_image |= style.properties_seen
                                        || clip.as_deref().is_some_and(|clip| !is_uncropped(clip))
                                        || mirror.as_deref().is_some_and(|mirror| mirror != "none");
                                    style.properties_seen = true;
                                }
                            }
                        }
                    }
                    depth += usize::from(start);
                }
                Event::End(_) => {
                    depth = depth.saturating_sub(1);
                    if depth == 2 {
                        active = None;
                    } else if depth == 1 {
                        container = None;
                    }
                }
                Event::Eof => return Ok(()),
                _ => {}
            }
        }
    }

    pub(super) fn alignment(&self, name: &str) -> Option<ImageAlignment> {
        if self.overflow {
            return None;
        }
        let mut current = name;
        for _ in 0..MAX_PARENT_STYLES {
            let style = self.paragraphs.get(current)?.as_ref()?;
            if let Some(alignment) = style.alignment {
                return alignment;
            }
            current = style.parent.as_deref()?;
        }
        None
    }

    pub(super) fn is_caption_style(&self, name: &str) -> bool {
        if self.overflow {
            return false;
        }
        let Some((alignment, _, _)) = CAPTION_STYLES.iter().find(|(_, id, _)| *id == name) else {
            return false;
        };
        self.paragraphs
            .get(name)
            .and_then(Option::as_ref)
            .is_some_and(|style| {
                style.common
                    && (style.alignment == Some(Some(*alignment))
                        || (*alignment == ImageAlignment::Inline && style.alignment.is_none()))
            })
    }

    pub(super) fn allows_native_geometry(&self, graphic_style: Option<&str>) -> bool {
        let Some(mut name) = graphic_style else {
            return true;
        };
        if self.overflow {
            return false;
        }
        for _ in 0..MAX_PARENT_STYLES {
            let Some(style) = self.graphics.get(name).and_then(Option::as_ref) else {
                return false;
            };
            if style.transforms_image {
                return false;
            }
            let Some(parent) = style.parent.as_deref() else {
                return true;
            };
            name = parent;
        }
        false
    }
}

fn is_uncropped(clip: &str) -> bool {
    clip == "auto"
        || clip
            .strip_prefix("rect(")
            .and_then(|clip| clip.strip_suffix(')'))
            .is_some_and(|clip| {
                let mut lengths = clip.split([',', ' ']).filter(|part| !part.is_empty());
                (0..4).all(|_| {
                    lengths
                        .next()
                        .is_some_and(|part| length_emu(part) == Some(0.0))
                }) && lengths.next().is_none()
            })
}

pub(super) fn neutral_graphic_properties(
    tag: &BytesStart<'_>,
    resolver: &NamespaceResolver,
) -> Result<bool, OdtError> {
    if resolver.resolve_element(tag.name()).0 != ResolveResult::Bound(STYLE_NAMESPACE) {
        return Ok(false);
    }
    for attribute in tag.attributes().with_checks(true) {
        let attribute = attribute.map_err(|error| xml_error("content.xml", error))?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let (ns, name) = resolver.resolve_attribute(attribute.key);
        let value = attribute.value.as_ref();
        let neutral = match (ns, name.as_ref()) {
            (ResolveResult::Bound(STYLE_NAMESPACE), b"mirror") => value == b"none",
            (ResolveResult::Bound(FO_NAMESPACE), b"clip") => {
                std::str::from_utf8(value).is_ok_and(is_uncropped)
            }
            (
                ResolveResult::Bound(DRAW_NAMESPACE),
                b"luminance" | b"contrast" | b"red" | b"green" | b"blue",
            ) => value == b"0%",
            (ResolveResult::Bound(DRAW_NAMESPACE), b"gamma" | b"image-opacity") => value == b"100%",
            (ResolveResult::Bound(DRAW_NAMESPACE), b"color-inversion") => value == b"false",
            (ResolveResult::Bound(DRAW_NAMESPACE), b"color-mode") => value == b"standard",
            _ => false,
        };
        if !neutral {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn length_emu(length: &str) -> Option<f64> {
    let (value, factor) = [
        ("in", 914_400.0),
        ("cm", 360_000.0),
        ("mm", 36_000.0),
        ("pt", 12_700.0),
    ]
    .iter()
    .find_map(|(unit, factor)| length.strip_suffix(unit).map(|value| (value, factor)))?;
    if value.is_empty()
        || value.len() > 18
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return None;
    }
    let emu = value.parse::<f64>().ok()? * factor;
    (0.0..=2_000_000.0).contains(&emu).then_some(emu)
}

pub(super) fn scale_percent(width: f64, height: f64, pixels: (u32, u32)) -> Option<u16> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let scale = (width.max(height) / EMU_PER_PERCENT).round();
    if !(25.0..=200.0).contains(&scale) {
        return None;
    }
    let (expected_width, expected_height) = scaled_image_extents_emu(Some(pixels), scale as u16);
    ((width - f64::from(expected_width)).abs() <= MAX_WRITER_ROUNDING_EMU
        && (height - f64::from(expected_height)).abs() <= MAX_WRITER_ROUNDING_EMU)
        .then_some(scale as u16)
}
