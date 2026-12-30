//! Glyphs made of several others, for the TrueType fonts embedded in a PDF.
//!
//! A letter with its marks (Thai ดื่, Lao ນ້ຳ, a Devanagari syllable) is drawn with several
//! glyphs, each at an offset. Written one after the other they do not read as one letter
//! everywhere: Edge puts a space where the pen moves between two marks, and neither Edge nor
//! Firefox looks at the actual text that says what is written. So the embedded font gets a
//! composite glyph for each of them, as fonts have for é, which stands for all of the text and
//! is drawn at once.

use ttf_parser::{RawFace, Tag};

/// A glyph inside another one, in font units from the origin of that one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Part {
    pub glyph: u16,
    pub x: i16,
    pub y: i16,
}

/// A glyph that draws its parts, with its advance in font units.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Composite {
    pub parts: Vec<Part>,
    pub advance: u16,
}

/// How many glyphs can be added to the font `data`: none if its outlines are not TrueType's.
pub(crate) fn room(data: &[u8]) -> usize {
    let glyphs = || {
        let font = RawFace::parse(data, 0).ok()?;
        font.table(Tag::from_bytes(b"glyf"))?;
        let maxp = font.table(Tag::from_bytes(b"maxp"))?;
        u16_at(maxp, 4).filter(|_| maxp.len() >= 32)
    };
    glyphs().map_or(0, |n| (u16::MAX - n) as usize)
}

/// A font with new glyphs after its own.
#[derive(Debug)]
pub(crate) struct Extended {
    pub data: Vec<u8>,
    /// The number of the first new glyph.
    pub first: u16,
    /// The box around all the glyphs, in font units.
    pub bbox: [i16; 4],
}

/// Adds `composites` to the TrueType font `data`, a subset without tables that go by the glyphs'
/// order other than those here. `None` if the font cannot be read or has no room for them.
pub(crate) fn append(data: &[u8], composites: &[Composite]) -> Option<Extended> {
    let font = RawFace::parse(data, 0).ok()?;
    let table = |tag: &[u8; 4]| font.table(Tag::from_bytes(tag));
    let (mut head, mut hhea, mut maxp) = (table(b"head")?.to_vec(), table(b"hhea")?.to_vec(), table(b"maxp")?.to_vec());
    let (loca, hmtx, mut glyf) = (table(b"loca")?, table(b"hmtx")?, table(b"glyf")?.to_vec());
    let first = u16_at(&maxp, 4)?;
    let count = first.checked_add(u16::try_from(composites.len()).ok()?)?;

    let long = u16_at(&head, 50)? != 0;
    let mut offsets = (0..=first as usize)
        .map(|i| if long { u32_at(loca, i * 4) } else { Some(u16_at(loca, i * 2)? as u32 * 2) })
        .collect::<Option<Vec<u32>>>()?;
    // The subsetter puts the number of full entries last, even in a table with bytes after it.
    let last_full = u16_at(&hhea, hhea.len().checked_sub(2)?)?.checked_sub(1)? as usize;
    hhea.truncate(36);
    // Past the last full entry, glyphs have its advance and a side bearing of their own.
    let mut metrics = (0..first as usize)
        .map(|i| {
            let bearing = if i <= last_full { i * 4 + 2 } else { last_full * 4 + 4 + (i - last_full - 1) * 2 };
            Some((u16_at(hmtx, i.min(last_full) * 4)?, i16_at(hmtx, bearing)?))
        })
        .collect::<Option<Vec<(u16, i16)>>>()?;
    let mut bbox = [i16_at(&head, 36)?, i16_at(&head, 38)?, i16_at(&head, 40)?, i16_at(&head, 42)?];

    for composite in composites {
        // Each part that draws something, and the box around all of them.
        let mut parts: Vec<Part> = Vec::new();
        let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for part in &composite.parts {
            let i = part.glyph as usize;
            let (start, end) = (*offsets.get(i)? as usize, *offsets.get(i + 1)? as usize);
            let Some(outline) = glyf.get(start..end).filter(|o| o.len() >= 10) else { continue };
            // Drawn alone, a glyph starts at its side bearing whatever its outline says; inside
            // another one it stays where its outline is.
            let x = part.x as i32 + metrics.get(i)?.1 as i32 - i16_at(outline, 2)? as i32;
            let y = part.y as i32;
            for (k, b) in bounds.iter_mut().enumerate() {
                let edge = i16_at(outline, 2 + k * 2)? as i32 + if k % 2 == 0 { x } else { y };
                *b = if k < 2 { edge.min(*b) } else { edge.max(*b) };
            }
            parts.push(Part { glyph: part.glyph, x: clamp(x), y: clamp(y) });
        }
        let bounds = bounds.map(clamp);
        if !parts.is_empty() {
            glyf.extend((-1i16).to_be_bytes());
            for (k, b) in bounds.into_iter().enumerate() {
                glyf.extend(b.to_be_bytes());
                bbox[k] = if k < 2 { b.min(bbox[k]) } else { b.max(bbox[k]) };
            }
            for (k, part) in parts.iter().enumerate() {
                const WORDS: u16 = 0x0001;
                const OFFSETS: u16 = 0x0002;
                const MORE: u16 = 0x0020;
                let flags = WORDS | OFFSETS | if k + 1 < parts.len() { MORE } else { 0 };
                glyf.extend(flags.to_be_bytes());
                glyf.extend(part.glyph.to_be_bytes());
                glyf.extend(part.x.to_be_bytes());
                glyf.extend(part.y.to_be_bytes());
            }
        }
        offsets.push(u32::try_from(glyf.len()).ok()?);
        metrics.push((composite.advance, if parts.is_empty() { 0 } else { bounds[0] }));
    }

    for (k, b) in bbox.into_iter().enumerate() {
        put(&mut head, 36 + k * 2, b as u16)?;
    }
    put(&mut head, 50, 1)?;
    let widest = metrics.iter().map(|&(advance, _)| advance).max()?.max(u16_at(&hhea, 10)?);
    put(&mut hhea, 10, widest)?;
    put(&mut hhea, 34, count)?;
    put(&mut maxp, 4, count)?;
    // What a rasterizer sets aside: at most the largest glyph for each part, one level deeper.
    let most = composites.iter().map(|c| c.parts.len()).max().unwrap_or(0).min(u16::MAX as usize) as u16;
    for (simple, composed) in [(6, 10), (8, 12)] {
        let largest = u16_at(&maxp, simple)?.max(u16_at(&maxp, composed)?);
        put(&mut maxp, composed, largest.saturating_mul(most.max(1)))?;
    }
    let (elements, depth) = (u16_at(&maxp, 28)?, u16_at(&maxp, 30)?);
    put(&mut maxp, 28, elements.max(most))?;
    put(&mut maxp, 30, depth.saturating_add(1))?;

    let tables: Vec<(Tag, Vec<u8>)> = font
        .table_records
        .into_iter()
        .filter_map(|record| {
            let bytes = match &record.tag.to_bytes() {
                b"head" => head.clone(),
                b"hhea" => hhea.clone(),
                b"maxp" => maxp.clone(),
                b"glyf" => glyf.clone(),
                b"loca" => offsets.iter().flat_map(|o| o.to_be_bytes()).collect(),
                b"hmtx" => metrics.iter().flat_map(|(a, b)| [a.to_be_bytes(), b.to_be_bytes()]).flatten().collect(),
                // Version 3: no names, which a PDF does not use.
                b"post" => [&[0, 3, 0, 0], font.table(record.tag)?.get(4..32)?].concat(),
                _ => font.table(record.tag)?.to_vec(),
            };
            Some((record.tag, bytes))
        })
        .collect();
    Some(Extended { data: write(&tables), first, bbox })
}

/// A TrueType font file with `tables`, in the order of their tags.
fn write(tables: &[(Tag, Vec<u8>)]) -> Vec<u8> {
    fn checksum(bytes: &[u8]) -> u32 {
        bytes.chunks(4).fold(0, |sum, word| {
            let mut padded = [0; 4];
            padded[..word.len()].copy_from_slice(word);
            sum.wrapping_add(u32::from_be_bytes(padded))
        })
    }
    let n = tables.len() as u16;
    let power = n.max(1).ilog2() as u16;
    let range = 16 << power;
    let mut out = vec![0, 1, 0, 0];
    for v in [n, range, power, n * 16 - range] {
        out.extend(v.to_be_bytes());
    }
    let mut body = Vec::new();
    let mut adjustment = None;
    for (tag, bytes) in tables {
        let offset = 12 + tables.len() * 16 + body.len();
        let start = body.len();
        body.extend_from_slice(bytes);
        body.resize(body.len().next_multiple_of(4), 0);
        if tag.to_bytes() == *b"head" {
            // Counted as zero, and set once the whole file is known.
            body[start + 8..start + 12].fill(0);
            adjustment = Some(offset + 8);
        }
        out.extend(tag.to_bytes());
        out.extend(checksum(&body[start..]).to_be_bytes());
        out.extend((offset as u32).to_be_bytes());
        out.extend((bytes.len() as u32).to_be_bytes());
    }
    out.extend(body);
    if let Some(at) = adjustment {
        let sum = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[at..at + 4].copy_from_slice(&sum.to_be_bytes());
    }
    out
}

fn clamp(v: i32) -> i16 {
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

fn u16_at(table: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(table.get(at..at + 2)?.try_into().ok()?))
}

fn i16_at(table: &[u8], at: usize) -> Option<i16> {
    u16_at(table, at).map(|v| v as i16)
}

fn u32_at(table: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(table.get(at..at + 4)?.try_into().ok()?))
}

fn put(table: &mut [u8], at: usize, value: u16) -> Option<()> {
    table.get_mut(at..at + 2)?.copy_from_slice(&value.to_be_bytes());
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttf_parser::{Face, GlyphId};

    fn font(file: &str) -> Vec<u8> {
        std::fs::read(format!("{}/assets/fonts/{file}.ttf", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn part(face: &Face, ch: char, x: i16, y: i16) -> Part {
        Part { glyph: face.glyph_index(ch).unwrap().0, x, y }
    }

    /// The glyphs of the font keep their numbers, widths and outlines, and the new ones follow.
    /// DejaVu Sans Mono gives most of its glyphs one width for all.
    #[test]
    fn new_glyphs_follow_those_of_the_font() {
        for file in ["DejaVuSans", "DejaVuSansMono"] {
            let data = font(file);
            let old = Face::parse(&data, 0).unwrap();
            let parts = vec![part(&old, 'o', 0, 0), part(&old, 'x', 700, -30)];
            let composites = [Composite { parts, advance: 1900 }, Composite { parts: vec![part(&old, ' ', 0, 0)], advance: 20 }];
            let Extended { data: bytes, first, .. } = append(&data, &composites).unwrap();
            let new = Face::parse(&bytes, 0).unwrap();
            assert_eq!((first, new.number_of_glyphs()), (old.number_of_glyphs(), old.number_of_glyphs() + 2));
            for g in (0..first).map(GlyphId) {
                let of = |f: &Face| (f.glyph_hor_advance(g), f.glyph_hor_side_bearing(g), f.glyph_bounding_box(g));
                assert_eq!(of(&new), of(&old), "{file}: glyph {g:?}");
            }
            let (o, x) =
                (old.glyph_bounding_box(old.glyph_index('o').unwrap()), old.glyph_bounding_box(old.glyph_index('x').unwrap()));
            let (both, o, x) = (new.glyph_bounding_box(GlyphId(first)).unwrap(), o.unwrap(), x.unwrap());
            assert_eq!((both.x_min, both.y_min), (o.x_min, o.y_min.min(x.y_min - 30)), "{file}");
            assert_eq!((both.x_max, both.y_max), (x.x_max + 700, o.y_max.max(x.y_max - 30)), "{file}");
            assert_eq!(new.glyph_hor_advance(GlyphId(first)), Some(1900));
            // A space draws nothing.
            assert_eq!(new.glyph_bounding_box(GlyphId(first + 1)), None);
            assert_eq!(new.glyph_hor_advance(GlyphId(first + 1)), Some(20));
        }
    }

    /// The outline of the Lao vowel sign am does not start at its side bearing in DejaVu Sans Mono:
    /// rasterizers move it there, but not inside another glyph.
    #[test]
    fn a_part_is_where_it_is_drawn_alone() {
        let data = font("DejaVuSansMono");
        let face = Face::parse(&data, 0).unwrap();
        let am = face.glyph_index('ຳ').unwrap();
        let bearing = face.glyph_hor_side_bearing(am).unwrap();
        assert_ne!(face.glyph_bounding_box(am).unwrap().x_min, bearing);
        let composite = Composite { parts: vec![part(&face, 'ຳ', 100, 0)], advance: 1233 };
        let Extended { data: bytes, first, .. } = append(&data, &[composite]).unwrap();
        let new = Face::parse(&bytes, 0).unwrap();
        assert_eq!(new.glyph_bounding_box(GlyphId(first)).unwrap().x_min, bearing + 100);
        assert_eq!(new.glyph_hor_side_bearing(GlyphId(first)), Some(bearing + 100));
    }

    /// The boxes of the font are around the new glyphs too.
    #[test]
    fn the_box_of_the_font_holds_the_new_glyphs() {
        let data = font("DejaVuSans");
        let old = Face::parse(&data, 0).unwrap();
        let parts = vec![part(&old, 'o', 0, 0), part(&old, 'o', 9000, 8000)];
        let Extended { data: bytes, first, bbox } = append(&data, &[Composite { parts, advance: 10253 }]).unwrap();
        let new = Face::parse(&bytes, 0).unwrap();
        let (before, after, glyph) =
            (old.global_bounding_box(), new.global_bounding_box(), new.glyph_bounding_box(GlyphId(first)).unwrap());
        assert_eq!((after.x_min, after.y_min), (before.x_min, before.y_min));
        assert_eq!((after.x_max, after.y_max), (glyph.x_max, glyph.y_max));
        assert_eq!(bbox, [after.x_min, after.y_min, after.x_max, after.y_max]);
        let hhea = RawFace::parse(&bytes, 0).unwrap().table(Tag::from_bytes(b"hhea")).unwrap();
        assert_eq!(u16_at(hhea, 10), Some(10253));
    }

    /// Each table's checksum is right, and the file adds up to the number the format sets.
    #[test]
    fn checksums_add_up() {
        fn sum(bytes: &[u8]) -> u32 {
            assert_eq!(bytes.len() % 4, 0);
            bytes.chunks(4).fold(0, |s, w| s.wrapping_add(u32::from_be_bytes(w.try_into().unwrap())))
        }
        let data = font("DejaVuSans");
        let parts = vec![part(&Face::parse(&data, 0).unwrap(), 'o', 0, 0)];
        let mut bytes = append(&data, &[Composite { parts, advance: 1253 }]).unwrap().data;
        assert_eq!(sum(&bytes), 0xB1B0_AFBA);
        let records: Vec<_> = RawFace::parse(&bytes, 0).unwrap().table_records.into_iter().collect();
        let head = records.iter().find(|r| r.tag == Tag::from_bytes(b"head")).unwrap().offset as usize;
        bytes[head + 8..head + 12].fill(0);
        for r in records {
            let (start, len) = (r.offset as usize, (r.length as usize).next_multiple_of(4));
            assert_eq!(sum(&bytes[start..start + len]), r.check_sum, "{}", r.tag);
        }
    }

    #[test]
    fn a_font_that_cannot_be_read_gets_no_glyphs() {
        let data = font("DejaVuSans");
        assert_eq!(room(&data), 65535 - 6253);
        assert_eq!(room(b"OTTO"), 0);
        for len in [0, 12, 300, data.len() / 2] {
            assert!(append(&data[..len], &[]).is_none(), "{len} bytes");
        }
    }
}
