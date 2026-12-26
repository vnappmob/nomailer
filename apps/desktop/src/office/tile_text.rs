//! How much text the cells of a tile may bring to the page.
//!
//! A cell can hold tens of thousands of characters, and the grid measures all of them for each
//! cell it paints, however little of them the cell shows. So a tile gets as many characters as its
//! cells have room for on the screen, several times over, and the longest texts give up the rest.
//! Ordinary tiles are far below that and stay as they are.
//!
//! The format is that of `amba_office::xlsx::tile_codec`.

use amba_office::xlsx::tile_codec::{
    CELL_COLOR, CELL_EDIT, CELL_FILL, CELL_FORMULA, HEADER_LEN, KIND_EMPTY, KIND_ERROR,
    KIND_NUMBER, KIND_TEXT, STYLE_LEN,
};

/// Pixels of a tile for each character. A character of the smallest readable text takes 30.
const PIXELS: f64 = 8.0;
/// The most characters of a tile, however large its cells are, and the fewest.
const MOST: usize = 256 << 10;
const FEWEST: usize = 2 << 10;
/// What a cut text ends with.
const CUT: &str = "\u{2026}";

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let taken = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// The sum of `count` sizes that are not marked as hidden.
    fn shown(&mut self, count: usize) -> Option<f64> {
        let sizes = self.take(count.checked_mul(4)?)?;
        let hidden = self.take(count.div_ceil(8))?;
        let sizes = sizes
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, size)| {
                let hides = hidden.get(i / 8)? >> (i % 8) & 1 == 1;
                let size = f32::from_le_bytes(*size);
                (!hides && size.is_finite()).then_some(f64::from(size))
            });
        Some(sizes.sum())
    }
}

/// A string of the tile that texts of cells are.
#[derive(Clone, Copy, Default)]
struct Text {
    chars: usize,
    cells: usize,
}

struct Tile<'a> {
    strings: Vec<&'a [u8]>,
    /// By the index of the string.
    texts: Vec<Text>,
    /// Where the styles begin, after the strings.
    rest: usize,
    /// How much of the screen its cells take at 100 %.
    pixels: f64,
}

fn read(tile: &[u8]) -> Option<Tile<'_>> {
    let mut head = Cursor {
        bytes: tile,
        at: 20,
    };
    let (rows, cols) = (head.u32()? as usize, head.u32()? as usize);
    let mut from = Cursor {
        bytes: tile,
        at: HEADER_LEN,
    };
    let count = from.u32()?;
    let mut strings = Vec::new();
    for _ in 0..count {
        let length = from.u32()? as usize;
        strings.push(from.take(length)?);
    }
    let rest = from.at;
    let mut texts = vec![Text::default(); strings.len()];
    let styles = from.u32()? as usize;
    from.take(styles.checked_mul(STYLE_LEN)?)?;
    for _ in 0..from.u32()? {
        from.take(4)?;
        let (kind, flags) = match from.take(4)? {
            [kind, flags, ..] => (*kind, *flags),
            _ => return None,
        };
        match kind {
            KIND_NUMBER => drop(from.take(8)?),
            KIND_TEXT | KIND_ERROR => drop(from.take(4)?),
            _ => {}
        }
        if kind != KIND_EMPTY {
            let text = from.u32()? as usize;
            if kind == KIND_TEXT {
                texts.get_mut(text)?.cells += 1;
            }
        }
        for (flag, bytes) in [
            (CELL_FORMULA, 4),
            (CELL_COLOR, 4),
            (CELL_FILL, 8),
            (CELL_EDIT, 4),
        ] {
            if flags & flag != 0 {
                from.take(bytes)?;
            }
        }
    }
    for (text, string) in texts.iter_mut().zip(&strings) {
        if text.cells > 0 {
            text.chars = std::str::from_utf8(string).ok()?.chars().count();
        }
    }
    let merges = from.u32()? as usize;
    from.take(merges.checked_mul(16)?)?;
    // Heights are in points and widths in characters.
    let height = from.shown(rows)? * 4.0 / 3.0;
    let width = from.shown(cols)? * 7.0;
    Some(Tile {
        strings,
        texts,
        rest,
        pixels: width * height,
    })
}

/// The longest a text may be so that all of them together have at most `room` characters.
fn longest(texts: &[Text], room: usize) -> Option<usize> {
    let all = |cap: usize| -> usize { texts.iter().map(|t| t.chars.min(cap) * t.cells).sum() };
    let most = texts.iter().map(|t| t.chars).max()?;
    if all(most) <= room {
        return None;
    }
    let (mut fits, mut over) = (0, most);
    while over - fits > 1 {
        let cap = fits + (over - fits) / 2;
        if all(cap) <= room {
            fits = cap;
        } else {
            over = cap;
        }
    }
    Some(fits)
}

/// The tile with its longest texts cut to what there is room for, `None` when `tile` is not one.
/// `zoom` is the part of its full size the sheet opens at; it is asked only when it matters.
pub fn fitted(tile: Vec<u8>, zoom: impl FnOnce() -> f64) -> Option<Vec<u8>> {
    let read = read(&tile)?;
    let room = |zoom: f64| ((read.pixels * zoom * zoom / PIXELS) as usize).clamp(FEWEST, MOST);
    // Most tiles are within the least a sheet at a tenth of its size would get.
    if longest(&read.texts, FEWEST).is_none() {
        return Some(tile);
    }
    let Some(cap) = longest(&read.texts, room(zoom().min(1.0))) else {
        return Some(tile);
    };
    let mut cut = tile.get(..HEADER_LEN)?.to_vec();
    cut.extend_from_slice(&u32::try_from(read.strings.len()).ok()?.to_le_bytes());
    for (text, string) in read.texts.iter().zip(&read.strings) {
        let (kept, end) = if text.cells > 0 && text.chars > cap {
            let string = std::str::from_utf8(string).ok()?;
            let at = string.char_indices().nth(cap).map_or(0, |(at, _)| at);
            (string.get(..at)?.as_bytes(), CUT)
        } else {
            (*string, "")
        };
        let length = u32::try_from(kept.len() + end.len()).ok()?;
        cut.extend_from_slice(&length.to_le_bytes());
        cut.extend_from_slice(kept);
        cut.extend_from_slice(end.as_bytes());
    }
    cut.extend_from_slice(tile.get(read.rest..)?);
    Some(cut)
}

#[cfg(test)]
mod tests {
    use amba_office::numfmt::Locale;
    use amba_office::xlsx::tile_codec::{DecodedTile, DecodedValue, decode_tile, encode_tile};
    use amba_office::xlsx::view::ViewWorkbook;
    use amba_office::zip_limits::Limits;

    use super::*;
    use crate::office::check::tests::package;

    /// The first tile of a sheet of these rows.
    fn tile(before: &str, rows: &str) -> Vec<u8> {
        let sheet = format!("<worksheet>{before}<sheetData>{rows}</sheetData></worksheet>");
        let book = r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="A" sheetId="1" r:id="s"/></sheets></workbook>"#;
        let rels = r#"<Relationships><Relationship Id="s" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="sheet.xml"/></Relationships>"#;
        let file = package(
            "xl/workbook.xml",
            &[
                ("xl/workbook.xml", book.as_bytes()),
                ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
                ("xl/sheet.xml", sheet.as_bytes()),
            ],
        );
        let limits = Limits::VIEW.with_max_ratio(u64::MAX);
        let book = ViewWorkbook::from_bytes_with_limits(file, &limits).unwrap();
        let sheet = book.sheet("A").unwrap();
        let styles = book.style_table(Locale::default()).unwrap();
        encode_tile(&sheet, &styles, 0, 0..64, 0..16)
    }

    /// Rows of 16 cells with a text of `length` characters each, and a number and a formula.
    fn rows(count: usize, length: usize) -> String {
        let row = |n: usize| {
            let cells: String = (0..16)
                .map(|c| {
                    let text = format!("{n}-{c} ").repeat(length)[..length].to_owned();
                    format!(r#"<c t="inlineStr"><is><t>{text}</t></is></c>"#)
                })
                .collect();
            format!("<row>{cells}</row>")
        };
        let last =
            r#"<row><c><v>1234567.25</v></c><c t="str"><f>A1&amp;"x"</f><v>short</v></c></row>"#;
        (0..count).map(row).collect::<String>() + last
    }

    fn chars(tile: &DecodedTile) -> usize {
        let text = |t: &Option<String>| t.as_ref().map_or(0, |t| t.chars().count());
        tile.cells.iter().map(|c| text(&c.text)).sum()
    }

    #[test]
    fn an_ordinary_tile_stays_as_it_is() {
        for (count, length) in [(63, 40), (2, 4000)] {
            let tile = tile("", &rows(count, length));
            assert_eq!(fitted(tile.clone(), || 1.0).unwrap(), tile);
        }
        // Long notes in rows as tall as they need.
        let note = "word ".repeat(800);
        let notes: String = (0..63)
            .map(|_| format!(r#"<row ht="400" customHeight="1"><c t="inlineStr"><is><t>{note}</t></is></c></row>"#))
            .collect();
        let cols = r#"<cols><col min="1" max="1" width="60" customWidth="1"/></cols>"#;
        let tile = tile(cols, &notes);
        assert_eq!(fitted(tile.clone(), || 1.0).unwrap(), tile);
    }

    #[test]
    fn long_texts_are_cut_to_the_room_there_is() {
        let long = tile("", &rows(63, 5000));
        let whole = decode_tile(&long).unwrap();
        let cut = decode_tile(&fitted(long.clone(), || 1.0).unwrap()).unwrap();
        // 1024 by 1280 pixels.
        assert!((100_000..200_000).contains(&chars(&cut)), "{}", chars(&cut));
        assert_eq!(cut.cells.len(), whole.cells.len());
        for (cut, whole) in cut.cells.iter().zip(&whole.cells) {
            assert_eq!(
                (cut.row, cut.col, cut.style),
                (whole.row, whole.col, whole.style)
            );
            assert_eq!(cut.formula, whole.formula);
            if let DecodedValue::Number(_) = whole.value {
                assert_eq!(cut.text, whole.text);
            } else if cut.text != whole.text {
                let text = cut.text.as_ref().unwrap();
                let start = text.strip_suffix(CUT).unwrap();
                assert!(whole.text.as_ref().unwrap().starts_with(start));
            }
        }
        assert_eq!(cut.cells.last().unwrap().text.as_deref(), Some("short"));
        assert_eq!(cut.styles.len(), whole.styles.len());
        assert_eq!(cut.row_heights, whole.row_heights);
        // A sheet that opens at half its size shows four times as much of itself.
        let half = decode_tile(&fitted(long, || 0.5).unwrap()).unwrap();
        assert!(chars(&half) * 3 < chars(&cut));
    }

    #[test]
    fn one_text_in_many_cells_counts_in_each() {
        let cell = |_| {
            r#"<c t="inlineStr"><is><t>LONG</t></is></c>"#.replace("LONG", &"\u{1ec7}".repeat(9000))
        };
        let row = format!("<row>{}</row>", (0..16).map(cell).collect::<String>());
        let cut = fitted(tile("", &row.repeat(60)), || 1.0).unwrap();
        let cut = decode_tile(&cut).unwrap();
        assert!(chars(&cut) < 200_000, "{}", chars(&cut));
    }

    #[test]
    fn what_is_no_tile_is_refused() {
        let good = tile("", &rows(63, 5000));
        assert!(fitted(good[..good.len() / 2].to_vec(), || 1.0).is_none());
        assert!(fitted(Vec::new(), || 1.0).is_none());
    }
}
