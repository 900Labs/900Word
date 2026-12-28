use super::{
    fixture_id, fixture_timestamp, heading_block_with_bookmark, list_item, page_region_paragraph,
};
use word_core::{
    AssetRef, Block, Document, ImageAlignment, ImageBlock, ImagePresentation, Inline, ListBlock,
    PageField,
};

type Color = [u8; 3];

pub fn visual_sample() -> Document {
    let mut document = Document::new_untitled();
    document.id = fixture_id(20);
    document.meta.title = "Harbor and Highlands Field Report".to_string();
    document.meta.created_at = fixture_timestamp();
    document.meta.modified_at = fixture_timestamp();

    let [harbor, highland] = survey_illustrations(&mut document);
    let section = &mut document.sections[0];
    section.id = fixture_id(21);
    section.page_regions.footer.blocks = vec![page_region_paragraph(vec![
        Inline::text("Report date "),
        Inline::field(PageField::DateMdyShort),
    ])];
    section.blocks = vec![
        heading_block_with_bookmark(1, &document.meta.title, "field-report"),
        Block::List(ListBlock {
            definition_id: "900w-ordered".to_string(),
            items: vec![
                list_item(1, "Survey the harbor"),
                list_item(2, "Trace the dawn skyline"),
                list_item(2, "Mark the waterline"),
                list_item(1, "Record the highland view"),
            ],
        }),
        Block::Image(harbor),
        Block::Image(highland),
    ];
    document
}

pub(super) fn survey_illustrations(document: &mut Document) -> [ImageBlock; 2] {
    let illustrations = [
        (
            "harbor-at-dawn.png",
            960,
            540,
            harbor_pixel as fn(i32, i32) -> Color,
            ImageAlignment::Center,
            200,
            "Harbor survey at dawn.",
            "A round sun and layered harbor skyline reflected in the water.",
        ),
        (
            "highland-valley.png",
            480,
            720,
            highland_pixel,
            ImageAlignment::Right,
            175,
            "Highland valley at dusk.",
            "A round moon over snowy mountain peaks and a winding river.",
        ),
    ];
    illustrations.map(
        |(name, width, height, paint, alignment, scale_percent, caption, alt)| {
            let bytes = encode_illustration(width, height, paint);
            document.assets.insert(
                name.to_string(),
                AssetRef {
                    id: name.to_string(),
                    media_type: "image/png".to_string(),
                    byte_len: bytes.len(),
                    bytes,
                    original_name: None,
                },
            );
            ImageBlock {
                asset_id: name.to_string(),
                presentation: ImagePresentation {
                    alignment,
                    scale_percent,
                    caption: Some(caption.to_string()),
                },
                alt_text: Some(alt.to_string()),
            }
        },
    )
}

fn encode_illustration(width: i32, height: i32, paint: fn(i32, i32) -> Color) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let edge = x.min(width - 1 - x).min(y).min(height - 1 - y);
            let color = match edge {
                0..=4 => [19, 38, 51],
                5..=6 => [240, 218, 180],
                7..=9 => [66, 94, 103],
                _ => paint(x, y),
            };
            pixels.extend_from_slice(&color);
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("generated PNG header");
    writer
        .write_image_data(&pixels)
        .expect("generated PNG pixels");
    writer.finish().expect("complete generated PNG");
    bytes
}

fn blend(from: Color, to: Color, weight: i32, scale: i32) -> Color {
    let weight = weight.clamp(0, scale);
    std::array::from_fn(|channel| {
        ((i32::from(from[channel]) * (scale - weight) + i32::from(to[channel]) * weight) / scale)
            as u8
    })
}

fn distance_squared(x: i32, y: i32, center_x: i32, center_y: i32) -> i32 {
    (x - center_x).pow(2) + (y - center_y).pow(2)
}

fn disk(background: Color, color: Color, squared_distance: i32, radius: i32) -> Color {
    // Work in squared distances and blend across a one-pixel ring for a smooth silhouette.
    blend(
        background,
        color,
        (radius + 1).pow(2) - squared_distance,
        4 * radius,
    )
}

fn ridge(x: i32, points: &[(i32, i32)]) -> i32 {
    for pair in points.windows(2) {
        let [(left, top), (right, bottom)] = pair else {
            unreachable!()
        };
        if x <= *right {
            return *top + (x - *left) * (*bottom - *top) / (*right - *left);
        }
    }
    points.last().expect("illustration ridge points").1
}

fn harbor_pixel(x: i32, y: i32) -> Color {
    const WATERLINE: i32 = 390;
    const FAR_RIDGE: &[(i32, i32)] = &[
        (0, 318),
        (119, 239),
        (201, 269),
        (304, 203),
        (362, 248),
        (448, 254),
        (563, 329),
        (650, 310),
        (761, 260),
        (810, 294),
        (875, 266),
        (960, 314),
    ];
    const NEAR_RIDGE: &[(i32, i32)] = &[
        (0, 345),
        (98, 318),
        (151, 335),
        (212, 292),
        (278, 321),
        (372, 350),
        (480, 338),
        (640, 366),
        (755, 328),
        (871, 301),
        (960, 348),
    ];
    // Left edge, width and roof height. The skyline steps down toward the harbor entrance.
    const BUILDINGS: &[(i32, i32, i32)] = &[
        (26, 43, 342),
        (70, 32, 326),
        (106, 52, 309),
        (159, 38, 350),
        (199, 31, 325),
        (231, 66, 267),
        (300, 58, 324),
        (361, 25, 314),
        (387, 46, 337),
        (437, 57, 292),
        (497, 35, 327),
        (538, 36, 348),
        (577, 38, 361),
        (617, 35, 350),
        (659, 24, 367),
    ];
    if y >= WATERLINE {
        let water_depth = y - WATERLINE;
        let water = blend([50, 119, 130], [16, 51, 74], water_depth, 145);
        let ripple = (x / (11 + water_depth / 12) + y * 7).rem_euclid(19);
        let shine = x.abs_diff(727) as i32;
        if y % 7 <= 1 && ripple < 8 && shine < 28 + water_depth {
            return blend(water, [233, 178, 115], 135 - shine, 145);
        }
        return blend(
            water,
            [124, 177, 175],
            if y % 11 == 2 && ripple < 10 {
                22
            } else {
                ripple
            },
            145,
        );
    }

    let mut sky = blend([37, 78, 118], [241, 179, 133], y, WATERLINE);
    let sun = distance_squared(x, y, 727, 164);
    sky = blend(sky, [254, 196, 132], (27_000 - sun) / 650, 100);
    sky = disk(sky, [255, 216, 152], sun, 57);
    let far = ridge(x, FAR_RIDGE);
    let near = ridge(x, NEAR_RIDGE);
    if y >= far {
        sky = blend([110, 127, 145], [127, 150, 152], y - far, 105);
    }
    if y >= near {
        sky = blend([58, 101, 114], [86, 128, 132], y - near, 85);
    }

    for &(left, width, roof) in BUILDINGS {
        if x >= left && x < left + width && y >= roof {
            let side = x - left >= width * 3 / 4;
            let wall = if side { [24, 66, 79] } else { [35, 77, 89] };
            let window = (x - left).rem_euclid(10) == 4 || (x - left).rem_euclid(10) == 5;
            if y > roof + 6 && y < WATERLINE - 5 && window && (y - roof) % 12 < 4 {
                return if ((y - roof) / 12 + x / 10) % 3 == 0 {
                    [242, 183, 118]
                } else {
                    [90, 139, 143]
                };
            }
            return if y < roof + 3 { [63, 107, 114] } else { wall };
        }
    }
    if y >= 384 && x < 684 {
        return [23, 58, 73];
    }
    sky
}

fn highland_pixel(x: i32, y: i32) -> Color {
    const FAR_RIDGE: &[(i32, i32)] = &[
        (0, 376),
        (68, 308),
        (101, 334),
        (159, 236),
        (191, 278),
        (255, 214),
        (310, 287),
        (361, 302),
        (408, 259),
        (480, 342),
    ];
    const NEAR_RIDGE: &[(i32, i32)] = &[
        (0, 419),
        (54, 377),
        (107, 405),
        (165, 431),
        (223, 465),
        (277, 440),
        (323, 399),
        (367, 373),
        (417, 342),
        (480, 404),
    ];
    const RIVER: &[(i32, i32)] = &[
        (450, 225),
        (485, 253),
        (523, 204),
        (572, 183),
        (623, 232),
        (667, 259),
        (720, 278),
    ];
    let moon = distance_squared(x, y, 347, 128);
    let mut color = blend([31, 45, 80], [190, 143, 142], y, 440);
    color = blend(color, [248, 203, 165], (19_000 - moon) / 730, 100);
    if moon < 49 * 49 {
        let crater =
            distance_squared(x, y, 330, 121) < 12 * 12 || distance_squared(x, y, 365, 143) < 8 * 8;
        color = disk(
            color,
            if crater {
                [220, 198, 185]
            } else {
                [249, 224, 186]
            },
            moon,
            48,
        );
    }
    for &(star_x, star_y) in &[
        (57, 75),
        (112, 121),
        (174, 89),
        (197, 138),
        (252, 51),
        (303, 73),
        (429, 102),
        (398, 174),
    ] {
        if distance_squared(x, y, star_x, star_y) <= 2 {
            color = [209, 195, 176];
        }
    }

    let far = ridge(x, FAR_RIDGE);
    let near = ridge(x, NEAR_RIDGE);
    if y >= far {
        let stratum = (y - far) / 5 + x / 17;
        let snowline = 347 - (x / 7).rem_euclid(17);
        color = if y <= snowline && y - far < 78 {
            blend([235, 222, 209], [162, 162, 178], stratum % 11, 12)
        } else {
            blend([91, 101, 125], [111, 121, 139], stratum % 17, 18)
        };
    }
    if y >= near {
        color = blend([62, 107, 112], [27, 68, 77], y - near, 210);
    }
    if y >= 459 {
        let depth = y - 455;
        let river = ridge(y, RIVER);
        if (x - river).abs() < 3 + depth / 5 {
            return blend(
                [98, 156, 169],
                [162, 190, 181],
                (x / 15 + y / 4).rem_euclid(13),
                15,
            );
        }
        if !(146..=364).contains(&x) && y > 511 {
            let base = 584 + (x / 18 * 21).rem_euclid(105);
            let height = 43 + (x / 24 * 11).rem_euclid(38);
            if y < base && y > base - height && (x % 24 - 12).abs() < (y - base + height) / 4 {
                return [24, 54, 67];
            }
        }
    }
    color
}
