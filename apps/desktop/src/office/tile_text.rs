//! How much text the cells of a tile may bring to the page.
//!
//! A cell can hold tens of thousands of characters, and the grid measures all of them for each
//! cell it paints, however little of them the cell shows. So a tile gets as many characters as its
//! cells have room for on the screen, several times over, and the longest texts give up the rest.
//! Ordinary tiles are far below that and stay as they are.
//!
//! A cell can also ask the page to repeat its text, or one character of it, until the cell is
//! full. How much that makes is estimated from the width of the cell, the columns beyond the tile
//! included, and the cells that ask for most show their text once.
//!
//! Sizes come from the file, which may name any number. Those the page works with are brought to
//! what a workbook can have, in the tiles and in the layout of the sheet.
//!
//! The format is that of `amba_office::xlsx::tile_codec`.

use std::collections::HashMap;

use amba_office::xlsx::tile_codec::{
    CELL_COLOR, CELL_EDIT, CELL_FILL, CELL_FORMULA, HEADER_LEN, KIND_EMPTY, KIND_ERROR,
    KIND_NUMBER, KIND_TEXT, STYLE_LEN,
};
use amba_office::xlsx::view::SheetLayout;
use unicode_normalization::char::is_combining_mark;

/// Pixels of a tile for each character. One of the smallest readable text takes about 30.
const PIXELS: f64 = 16.0;
/// What every cell that shows may bring, however small it is.
const EACH: usize = 24;
/// The most characters of a tile, however large its cells are, and the fewest.
const MOST: usize = 256 << 10;
const FEWEST: usize = 2 << 10;
/// What a cut text ends with. A number shows signs instead, as one that is too wide does: some of
/// its digits would be another number.
const CUT: &str = "\u{2026}";
const NO_NUMBER: &str = "###";

/// The part of the size of its font a character takes of the width of a cell at least. The page
/// makes it so when it fills a cell, at every zoom and in every font (`ui/office/textWidths.ts`).
const LEAST: f64 = 0.1;
/// The most characters that filling one cell may make. Most take twice the least or more, so these
/// are more than twice the width of a large screen.
const FILLED: f64 = 8192.0;
/// Pixels of a tile for each character that filling its cells makes, and the most of them.
const FILLED_PIXELS: f64 = 12.0;
const FILLED_MOST: f64 = (1 << 20) as f64;
/// The horizontal alignments of a style, and where the style has it.
const ALIGN_AT: usize = 9;
const ALIGN_FILL: u8 = 4;
const ALIGN_LEFT: u8 = 1;
/// Where a style says that a text shrinks to its cell, and the smallest size it gets, in points.
const SHRINKS_AT: usize = 11;
const SHRINKS: u8 = 2;
const SMALLEST: f64 = 1.0;

/// The sizes of fonts and heights of rows there can be, in points, what a font that says none has,
/// and where a style has the size.
const FONTS: (f64, f64) = (1.0, 409.0);
const FONT: f64 = 11.0;
const FONT_AT: usize = 4;
const TALLEST: f64 = 409.5;
/// The pixels of a digit in the font of the workbook, and what it has in the usual one.
const DIGITS: (f64, f64) = (1.0, 512.0);
const DIGIT: f64 = 7.0;
/// Percent.
const ZOOMS: (u32, u32) = (10, 400);

/// The widest column there can be, in characters, and the last one.
const WIDEST: f64 = 255.0;
const LAST_COL: u32 = 16_383;

/// The size of a font as a workbook can have it.
fn font_size(points: f64) -> f64 {
    if points.is_finite() && points > 0.0 {
        points.clamp(FONTS.0, FONTS.1)
    } else {
        FONT
    }
}

/// The layout with every size as a workbook can have it.
pub fn tame(layout: &mut SheetLayout) {
    let within = |size: f64, most: f64| {
        if size.is_nan() {
            0.0
        } else {
            size.clamp(0.0, most)
        }
    };
    layout.default_row_height = within(layout.default_row_height, TALLEST);
    layout.default_col_width = within(layout.default_col_width, WIDEST);
    for row in &mut layout.rows {
        row.size = within(row.size, TALLEST);
    }
    for col in &mut layout.cols {
        col.size = within(col.size, WIDEST);
    }
    let digit = layout.max_digit_width;
    layout.max_digit_width = if digit.is_finite() && digit > 0.0 {
        digit.clamp(DIGITS.0, DIGITS.1)
    } else {
        DIGIT
    };
    // The widest column, with room for how the pixels of a width are rounded.
    let widest = (WIDEST + 1.0) * layout.max_digit_width;
    layout.default_col_width_px = layout.default_col_width_px.min(widest as u32);
    layout.zoom = layout.zoom.map(|zoom| zoom.clamp(ZOOMS.0, ZOOMS.1));
}

/// What a tile does not say of its sheet.
pub struct Sheet {
    /// The part of its full size the sheet opens at.
    zoom: f64,
    /// Pixels of a character, the unit of widths.
    digit: f64,
    /// The width of the columns that are not among the next, which are first, last and width.
    col: f64,
    cols: Vec<(u32, u32, f64)>,
}

/// Of a sheet nothing is known of, every column beyond the tile counts as the widest.
impl Default for Sheet {
    fn default() -> Sheet {
        Sheet {
            zoom: 1.0,
            digit: DIGIT,
            col: WIDEST,
            cols: Vec::new(),
        }
    }
}

impl From<&SheetLayout> for Sheet {
    fn from(layout: &SheetLayout) -> Sheet {
        let width = |hidden: bool, size: f64| if hidden { 0.0 } else { size };
        Sheet {
            zoom: f64::from(layout.zoom.unwrap_or(100)) / 100.0,
            digit: layout.max_digit_width,
            col: layout.default_col_width,
            cols: layout
                .cols
                .iter()
                .map(|c| (c.first, c.last, width(c.hidden, c.size)))
                .collect(),
        }
    }
}

impl Sheet {
    /// The width of these columns together, in pixels.
    fn width(&self, first: u32, last: u32) -> f64 {
        let last = last.min(LAST_COL);
        let mut others = f64::from((last + 1).saturating_sub(first));
        let mut width = 0.0;
        for (from, to, size) in &self.cols {
            let (from, to) = (first.max(*from), last.min(*to));
            if from <= to {
                let count = f64::from(to - from + 1);
                width += count * size;
                others -= count;
            }
        }
        (width + others.max(0.0) * self.col) * self.digit
    }
}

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

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// `count` sizes, those marked as hidden as 0.
    fn sizes(&mut self, count: usize) -> Option<Vec<f64>> {
        let sizes = self.take(count.checked_mul(4)?)?;
        let hidden = self.take(count.div_ceil(8))?;
        let shown = |(i, size): (usize, &[u8; 4])| {
            let hides = hidden
                .get(i / 8)
                .is_none_or(|bits| bits >> (i % 8) & 1 == 1);
            let size = f32::from_le_bytes(*size);
            if !hides && size.is_finite() {
                f64::from(size)
            } else {
                0.0
            }
        };
        Some(
            sizes
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .map(shown)
                .collect(),
        )
    }
}

/// A string of the tile that texts of cells are.
#[derive(Clone, Copy, Default)]
struct Text {
    chars: usize,
    /// The cells that show it.
    cells: usize,
    number: bool,
}

/// A cell with a text.
struct Cell {
    /// Where its record is in the tile.
    at: usize,
    /// The character that fills it, and where the tile says so.
    filler: Option<(char, usize)>,
    row: u32,
    col: u32,
    style: usize,
    number: bool,
    text: usize,
}

struct Tile<'a> {
    strings: Vec<&'a [u8]>,
    /// By the index of the string.
    texts: Vec<Text>,
    styles: &'a [u8],
    /// Where the cells begin, and end.
    cells_at: usize,
    cells: Vec<Cell>,
    cells_end: usize,
    /// The cells that show.
    shown: usize,
    /// How much of the screen its cells take at 100 %.
    pixels: f64,
    /// By its first row and column, the last column of each block that is one cell.
    merged: HashMap<(u32, u32), u32>,
    first_col: u32,
    /// In pixels.
    cols: Vec<f64>,
}

fn read<'a>(tile: &'a [u8], sheet: &Sheet) -> Option<Tile<'a>> {
    let mut head = Cursor {
        bytes: tile,
        at: 12,
    };
    let (first_row, first_col) = (head.u32()?, head.u32()?);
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
    let styles = from.u32()? as usize;
    let styles = from.take(styles.checked_mul(STYLE_LEN)?)?;
    let cells_at = from.at;
    let mut cells = Vec::new();
    let mut row = first_row;
    for _ in 0..from.u32()? {
        let at = from.at;
        row = row.checked_add(u32::from(from.u16()?))?;
        let col = first_col.checked_add(u32::from(from.u16()?))?;
        let (kind, flags) = match from.take(2)? {
            [kind, flags] => (*kind, *flags),
            _ => return None,
        };
        let style = usize::from(from.u16()?);
        match kind {
            KIND_NUMBER => drop(from.take(8)?),
            KIND_TEXT | KIND_ERROR => drop(from.take(4)?),
            _ => {}
        }
        let text = if kind == KIND_EMPTY {
            None
        } else {
            Some(from.u32()? as usize)
        };
        let mut filler = None;
        for (flag, bytes) in [
            (CELL_FORMULA, 4),
            (CELL_COLOR, 4),
            (CELL_FILL, 8),
            (CELL_EDIT, 4),
        ] {
            if flags & flag != 0 {
                let at = from.at;
                let taken = from.take(bytes)?;
                if let (CELL_FILL, Some(c)) = (flag, taken.last_chunk::<4>()) {
                    let c = char::from_u32(u32::from_le_bytes(*c));
                    filler = Some((c.unwrap_or_default(), at));
                }
            }
        }
        if let Some(text) = text {
            cells.push(Cell {
                at,
                filler,
                row,
                col,
                style,
                number: kind == KIND_NUMBER,
                text,
            });
        }
    }
    let cells_end = from.at;
    let mut merged = HashMap::new();
    for _ in 0..from.u32()? {
        let (row, col, _, last) = (from.u32()?, from.u32()?, from.u32()?, from.u32()?);
        merged.insert((row, col), last);
    }
    // Heights are in points and widths in characters.
    let rows: Vec<f64> = from.sizes(rows)?.iter().map(|h| h * 4.0 / 3.0).collect();
    let cols: Vec<f64> = from.sizes(cols)?.iter().map(|w| w * sheet.digit).collect();

    let mut texts = vec![Text::default(); strings.len()];
    let mut shown = 0;
    for cell in &cells {
        let text = texts.get_mut(cell.text)?;
        let has_size = |sizes: &[f64], at: u32| sizes.get(at as usize).is_some_and(|s| *s > 0.0);
        // The first cell of a block shows in all of it.
        if merged.contains_key(&(cell.row, cell.col))
            || has_size(&rows, cell.row - first_row) && has_size(&cols, cell.col - first_col)
        {
            text.cells += 1;
            text.number |= cell.number;
            shown += 1;
        }
    }
    for (text, string) in texts.iter_mut().zip(&strings) {
        if text.cells > 0 {
            text.chars = std::str::from_utf8(string).ok()?.chars().count();
        }
    }
    Some(Tile {
        strings,
        texts,
        styles,
        cells_at,
        cells,
        cells_end,
        shown,
        pixels: rows.iter().sum::<f64>() * cols.iter().sum::<f64>(),
        merged,
        first_col,
        cols,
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

impl Tile<'_> {
    /// The records of the cells that ask for more than they get.
    fn overfilled(&self, sheet: &Sheet) -> Vec<&Cell> {
        let mut fills: Vec<(f64, &Cell)> = self
            .cells
            .iter()
            .filter_map(|cell| Some((self.filled(cell, sheet)?, cell)))
            .collect();
        fills.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut room = (self.pixels / FILLED_PIXELS).clamp(FEWEST as f64, FILLED_MOST);
        fills.retain(|(chars, _)| {
            room -= chars;
            *chars > FILLED || room < 0.0
        });
        let mut cells: Vec<&Cell> = fills.into_iter().map(|(_, cell)| cell).collect();
        cells.sort_by_key(|cell| cell.at);
        cells
    }

    fn style(&self, cell: &Cell) -> Option<&[u8; STYLE_LEN]> {
        self.styles.as_chunks::<STYLE_LEN>().0.get(cell.style)
    }

    /// The width of a cell, or of the block it stands for.
    fn width(&self, cell: &Cell, sheet: &Sheet) -> f64 {
        let last = self.merged.get(&(cell.row, cell.col));
        let last = last.map_or(cell.col, |last| (*last).max(cell.col));
        let here = |col: u32| (col - self.first_col) as usize;
        let within = self.cols.get(here(cell.col)..).unwrap_or_default();
        let width: f64 = within.iter().take((last - cell.col) as usize + 1).sum();
        let beyond = self.first_col.saturating_add(self.cols.len() as u32);
        if last < beyond {
            width
        } else {
            width + sheet.width(beyond.max(cell.col), last)
        }
    }

    /// How many characters the page makes at most to fill this cell; `None` when it is not one to
    /// fill.
    fn filled(&self, cell: &Cell, sheet: &Sheet) -> Option<f64> {
        let style = self.style(cell)?;
        let text = std::str::from_utf8(self.strings.get(cell.text)?).ok()?;
        let mut points = font_size(size_of(style)?);
        let count = match cell.filler {
            // It belongs to the character before it, and more of them make one character still.
            Some((c, _)) if is_combining_mark(c) => return Some(f64::INFINITY),
            // The page fills with the character even where the style asks for the text.
            Some((c, _)) => c.len_utf16(),
            None if style.get(ALIGN_AT) == Some(&ALIGN_FILL) => {
                // It gets smaller first, and is then repeated.
                if style.get(SHRINKS_AT)? & SHRINKS != 0 {
                    points = points.min(SMALLEST);
                }
                text.encode_utf16().count()
            }
            None => return None,
        };
        let least = points * 4.0 / 3.0 * LEAST;
        Some((self.width(cell, sheet) / least).max(count as f64))
    }
}

/// The size of the font of a style, as the file says it.
fn size_of(style: &[u8; STYLE_LEN]) -> Option<f64> {
    let bytes = style.get(FONT_AT..)?.first_chunk::<4>()?;
    Some(f64::from(f32::from_le_bytes(*bytes)))
}

/// The styles with every size of a font as a workbook can have it.
fn tamed_styles(styles: &[u8]) -> Vec<u8> {
    let mut out = styles.to_vec();
    for style in out.as_chunks_mut::<STYLE_LEN>().0 {
        let Some(size) = size_of(style) else { continue };
        if let Some(at) = style.get_mut(FONT_AT..FONT_AT + 4)
            && font_size(size) != size
        {
            at.copy_from_slice(&(font_size(size) as f32).to_le_bytes());
        }
    }
    out
}

/// Appends the strings of the tile, those of cells no longer than `cap`.
fn write_strings(tile: &Tile<'_>, cap: usize, out: &mut Vec<u8>) -> Option<()> {
    out.extend_from_slice(&u32::try_from(tile.strings.len()).ok()?.to_le_bytes());
    for (text, string) in tile.texts.iter().zip(&tile.strings) {
        let (kept, end) = if text.cells == 0 || text.chars <= cap {
            (*string, "")
        } else if text.number {
            (&[][..], NO_NUMBER)
        } else {
            let string = std::str::from_utf8(string).ok()?;
            let at = string.char_indices().nth(cap).map_or(0, |(at, _)| at);
            (string.get(..at)?.as_bytes(), CUT)
        };
        let length = u32::try_from(kept.len() + end.len()).ok()?;
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(kept);
        out.extend_from_slice(end.as_bytes());
    }
    Some(())
}

/// Appends the styles and the cells of the tile, without what fills the cells `once`. Those get
/// styles of their own, since other cells may share the ones they have.
fn write_cells(
    bytes: &[u8],
    tile: &Tile<'_>,
    styles: &[u8],
    once: &[&Cell],
    out: &mut Vec<u8>,
) -> Option<()> {
    let count = styles.len() / STYLE_LEN;
    let mut own: HashMap<usize, u16> = HashMap::new();
    let mut added = Vec::new();
    for cell in once {
        let mut style = *styles.as_chunks::<STYLE_LEN>().0.get(cell.style)?;
        if style.get(ALIGN_AT) == Some(&ALIGN_FILL) && !own.contains_key(&cell.style) {
            *style.get_mut(ALIGN_AT)? = ALIGN_LEFT;
            own.insert(cell.style, u16::try_from(count + own.len()).ok()?);
            added.extend_from_slice(&style);
        }
    }
    let count = u32::try_from(count + own.len()).ok()?;
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(styles);
    out.extend_from_slice(&added);
    let mut from = tile.cells_at;
    for cell in once {
        // A record begins with two bytes each for the row and the column, one for the kind.
        out.extend_from_slice(bytes.get(from..cell.at + 5)?);
        let flags = bytes.get(cell.at + 5)? & !CELL_FILL;
        let style = own.get(&cell.style).copied();
        let style = style.map_or_else(|| u16::try_from(cell.style).ok(), Some)?;
        out.push(flags);
        out.extend_from_slice(&style.to_le_bytes());
        from = cell.at + 8;
        if let Some((_, at)) = cell.filler {
            out.extend_from_slice(bytes.get(from..at)?);
            from = at + 8;
        }
    }
    out.extend_from_slice(bytes.get(from..tile.cells_end)?);
    Some(())
}

/// The tile with its longest texts cut to what there is room for, without what fills the cells that
/// would take too much of it, and with sizes of fonts as a workbook can have them; `None` when `bytes` is not a tile.
pub fn fitted(bytes: Vec<u8>, sheet: &Sheet) -> Option<Vec<u8>> {
    let tile = read(&bytes, sheet)?;
    let zoom = sheet.zoom.min(1.0);
    let room = (tile.pixels * zoom * zoom / PIXELS) as usize;
    let room = room.max(tile.shown * EACH).clamp(FEWEST, MOST);
    let cap = longest(&tile.texts, room);
    let once = tile.overfilled(sheet);
    let styles = tamed_styles(tile.styles);
    if cap.is_none() && once.is_empty() && styles == tile.styles {
        return Some(bytes);
    }
    let mut out = bytes.get(..HEADER_LEN)?.to_vec();
    write_strings(&tile, cap.unwrap_or(usize::MAX), &mut out)?;
    write_cells(&bytes, &tile, &styles, &once, &mut out)?;
    out.extend_from_slice(bytes.get(tile.cells_end..)?);
    Some(out)
}

#[cfg(test)]
mod tests {
    use amba_office::numfmt::Locale;
    use amba_office::xlsx::tile_codec::{DecodedTile, DecodedValue, decode_tile, encode_tile};
    use amba_office::xlsx::view::{ViewWorkbook, sheet_layout};
    use amba_office::zip_limits::Limits;

    use super::*;
    use crate::office::check::tests::package;

    /// The first tile of a sheet of these rows.
    fn tile(before: &str, rows: &str) -> Vec<u8> {
        tile_and_sheet(before, rows, "").0
    }

    fn tile_and_sheet(before: &str, rows: &str, after: &str) -> (Vec<u8>, Sheet) {
        tile_of(STYLES, before, rows, after)
    }

    fn layout_of(before: &str, rows: &str) -> SheetLayout {
        sheet_layout(&book(STYLES, before, rows, "").sheet("A").unwrap())
    }

    fn tile_of(styles: &str, before: &str, rows: &str, after: &str) -> (Vec<u8>, Sheet) {
        let book = book(styles, before, rows, after);
        let sheet = book.sheet("A").unwrap();
        let styles = book.style_table(Locale::default()).unwrap();
        let tile = encode_tile(&sheet, &styles, 0, 0..64, 0..16);
        (tile, Sheet::from(&sheet_layout(&sheet)))
    }

    fn book(styles: &str, before: &str, rows: &str, after: &str) -> ViewWorkbook {
        let sheet = format!("<worksheet>{before}<sheetData>{rows}</sheetData>{after}</worksheet>");
        // Format 4 makes a long text of any number.
        let many = styles.replace("LONG", &format!("&quot;{}&quot;0", "x".repeat(240)));
        let book = r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="A" sheetId="1" r:id="s"/></sheets></workbook>"#;
        let rels = r#"<Relationships><Relationship Id="s" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="sheet.xml"/><Relationship Id="t" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
        let file = package(
            "xl/workbook.xml",
            &[
                ("xl/workbook.xml", book.as_bytes()),
                ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
                ("xl/sheet.xml", sheet.as_bytes()),
                ("xl/styles.xml", many.as_bytes()),
            ],
        );
        let limits = Limits::VIEW.with_max_ratio(u64::MAX);
        ViewWorkbook::from_bytes_with_limits(file, &limits).unwrap()
    }

    /// The styles 1, aligned to fill, 2, a format that fills with dots, and 5, that fills after it
    /// shrank.
    const STYLES: &str = r#"<styleSheet><numFmts count="2"><numFmt numFmtId="170" formatCode="0*."/><numFmt numFmtId="171" formatCode="LONG"/></numFmts><fonts count="2"><font><sz val="11"/></font><font><sz val="1"/></font></fonts><fills count="1"><fill/></fills><borders count="1"><border/></borders><cellXfs count="6"><xf/><xf applyAlignment="1"><alignment horizontal="fill"/></xf><xf numFmtId="170" applyNumberFormat="1"/><xf fontId="1" applyFont="1" applyAlignment="1"><alignment horizontal="fill"/></xf><xf numFmtId="171" applyNumberFormat="1"/><xf applyAlignment="1"><alignment horizontal="fill" shrinkToFit="1"/></xf></cellXfs></styleSheet>"#;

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
        for (count, length) in [(63, 40), (1, 4000)] {
            let tile = tile("", &rows(count, length));
            assert_eq!(fitted(tile.clone(), &Sheet::default()).unwrap(), tile);
        }
        // Long notes in rows as tall as they need.
        let note = "word ".repeat(800);
        let notes: String = (0..63)
            .map(|_| format!(r#"<row ht="400" customHeight="1"><c t="inlineStr"><is><t>{note}</t></is></c></row>"#))
            .collect();
        let cols = r#"<cols><col min="1" max="1" width="60" customWidth="1"/></cols>"#;
        let tile = tile(cols, &notes);
        assert_eq!(fitted(tile.clone(), &Sheet::default()).unwrap(), tile);
    }

    #[test]
    fn long_texts_are_cut_to_the_room_there_is() {
        let long = tile("", &rows(63, 5000));
        let whole = decode_tile(&long).unwrap();
        let cut = decode_tile(&fitted(long.clone(), &Sheet::default()).unwrap()).unwrap();
        // 1024 by 1280 pixels.
        assert!((60_000..100_000).contains(&chars(&cut)), "{}", chars(&cut));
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
        let half = Sheet {
            zoom: 0.5,
            ..Sheet::default()
        };
        let half = decode_tile(&fitted(long, &half).unwrap()).unwrap();
        assert!(chars(&half) * 3 < chars(&cut));
    }

    #[test]
    fn one_text_in_many_cells_counts_in_each() {
        let cell = |_| {
            r#"<c t="inlineStr"><is><t>LONG</t></is></c>"#.replace("LONG", &"\u{1ec7}".repeat(9000))
        };
        let row = format!("<row>{}</row>", (0..16).map(cell).collect::<String>());
        let cut = fitted(tile("", &row.repeat(60)), &Sheet::default()).unwrap();
        let cut = decode_tile(&cut).unwrap();
        assert!(chars(&cut) < 200_000, "{}", chars(&cut));
    }

    #[test]
    fn what_is_no_tile_is_refused() {
        let good = tile("", &rows(63, 5000));
        assert!(fitted(good[..good.len() / 2].to_vec(), &Sheet::default()).is_none());
        assert!(fitted(Vec::new(), &Sheet::default()).is_none());
    }

    #[test]
    fn the_page_counts_on_the_same_least_width() {
        let page = include_str!("../../../../ui/office/textWidths.ts");
        assert!(page.contains(&format!("export const LEAST = {LEAST};")));
    }

    fn text_cell(at: &str, style: u32, text: &str) -> String {
        format!(r#"<c r="{at}" s="{style}" t="inlineStr"><is><t>{text}</t></is></c>"#)
    }

    /// Whether the page fills the cell, by its place in the tile.
    fn fills(tile: &DecodedTile, cell: usize) -> bool {
        let cell = &tile.cells[cell];
        cell.fill.is_some() || tile.styles[cell.style as usize].h_align == ALIGN_FILL
    }

    #[test]
    fn ordinary_cells_are_filled() {
        // Every cell of the tile, in both ways.
        let row = |r: u32| {
            let cells: String = ('A'..='P')
                .map(|c| match r % 2 {
                    0 => text_cell(&format!("{c}{r}"), 1, "-="),
                    _ => format!(r#"<c r="{c}{r}" s="2"><v>1250</v></c>"#),
                })
                .collect();
            format!(r#"<row r="{r}">{cells}</row>"#)
        };
        let rows: String = (1..=64).map(row).collect();
        let (all, sheet) = tile_and_sheet("", &rows, "");
        assert_eq!(fitted(all.clone(), &sheet).unwrap(), all);
        // One title over 26 columns, more than the tile has.
        let title = format!(r#"<row r="1">{}</row>"#, text_cell("A1", 1, "*"));
        let merge = r#"<mergeCells><mergeCell ref="A1:Z1"/></mergeCells>"#;
        let (title, sheet) = tile_and_sheet("", &title, merge);
        assert_eq!(fitted(title.clone(), &sheet).unwrap(), title);
        assert!(fills(&decode_tile(&title).unwrap(), 0));
    }

    #[test]
    fn a_cell_too_wide_to_fill_shows_its_text_once() {
        let rows = format!(
            r#"<row r="1">{}{}</row><row r="2"><c r="A2" s="2"><v>7</v></c><c r="B2" s="2"><v>7</v></c></row>"#,
            text_cell("A1", 1, "."),
            text_cell("Q1", 1, "."),
        );
        let merges =
            r#"<mergeCells><mergeCell ref="A1:P1"/><mergeCell ref="B2:XFD2"/></mergeCells>"#;
        // Of the first only the columns of the tile count, of the last those beyond it.
        for (cols, first) in [
            ("", true),
            (
                r#"<col min="1" max="16" width="255" customWidth="1"/>"#,
                false,
            ),
        ] {
            let cols = if cols.is_empty() {
                String::new()
            } else {
                format!("<cols>{cols}</cols>")
            };
            let (tile, sheet) = tile_and_sheet(&cols, &rows, merges);
            let fitted = decode_tile(&fitted(tile, &sheet).unwrap()).unwrap();
            assert_eq!(fills(&fitted, 0), first);
            assert!(fills(&fitted, 1));
            assert!(!fills(&fitted, 2));
            let texts: Vec<_> = fitted.cells.iter().map(|c| c.text.as_deref()).collect();
            assert_eq!(texts, [Some("."), Some("7"), Some("7")]);
        }
    }

    #[test]
    fn small_characters_do_not_fill_a_whole_tile() {
        // Each cell alone is within what one cell may take.
        for (style, text) in [(3, "."), (5, "=-=-")] {
            let row = |r: u32| {
                let cells: String = ('A'..='P')
                    .map(|c| text_cell(&format!("{c}{r}"), style, text))
                    .collect();
                format!(r#"<row r="{r}">{cells}</row>"#)
            };
            let rows: String = (1..=64).map(row).collect();
            let cols = r#"<cols><col min="1" max="16" width="60" customWidth="1"/></cols>"#;
            let (tile, sheet) = tile_and_sheet(cols, &rows, "");
            let fitted = decode_tile(&fitted(tile, &sheet).unwrap()).unwrap();
            let filled = (0..fitted.cells.len())
                .filter(|n| fills(&fitted, *n))
                .count();
            assert!(
                (1..fitted.cells.len() * 2 / 3).contains(&filled),
                "{filled}"
            );
        }
    }

    #[test]
    fn a_mark_does_not_fill_a_cell() {
        for (filler, stays) in [
            (".", true),
            ("\u{4e2d}", true),
            ("\u{301}", false),
            ("\u{eb1}", false),
        ] {
            let styles = STYLES.replace("0*.", &format!("0*{filler}"));
            let (tile, sheet) = tile_of(&styles, "", r#"<row><c s="2"><v>7</v></c></row>"#, "");
            let shown = decode_tile(&fitted(tile, &sheet).unwrap()).unwrap();
            assert_eq!(shown.cells[0].fill.is_some(), stays, "{filler:?}");
            assert_eq!(shown.cells[0].text.as_deref(), Some("7"));
        }
    }

    #[test]
    fn sizes_are_those_a_workbook_can_have() {
        for (size, shown) in [
            ("11", 11.0),
            ("409", 409.0),
            ("0.2", 1.0),
            ("-5", 11.0),
            ("inf", 11.0),
            ("NaN", 11.0),
            ("1e25", 409.0),
            ("1e300", 11.0),
        ] {
            let styles = STYLES.replacen(r#"<sz val="11"/>"#, &format!(r#"<sz val="{size}"/>"#), 1);
            let row = format!(r#"<row r="1">{}</row>"#, text_cell("A1", 1, "=-"));
            let (tile, sheet) = tile_of(&styles, "", &row, "");
            let tile = decode_tile(&fitted(tile, &sheet).unwrap()).unwrap();
            let size_shown = tile.styles[tile.cells[0].style as usize].font_size;
            assert!(
                (f64::from(size_shown) - shown).abs() < 1e-6,
                "{size}: {size_shown}"
            );
        }
        for size in ["-5", "0", "1e-9", "15", "1e300", "inf", "NaN"] {
            let before = format!(
                r#"<sheetViews><sheetView zoomScale="4000000000"/></sheetViews><sheetFormatPr defaultColWidth="{size}" defaultRowHeight="{size}" customHeight="1"/><cols><col min="2" max="3" width="{size}" customWidth="1"/></cols>"#
            );
            let row = format!(
                r#"<row r="1" ht="{size}" customHeight="1">{}</row>"#,
                text_cell("A1", 1, "=-")
            );
            let mut layout = layout_of(&before, &row);
            tame(&mut layout);
            let rows = layout
                .rows
                .iter()
                .map(|r| r.size)
                .chain([layout.default_row_height]);
            let cols = layout
                .cols
                .iter()
                .map(|c| c.size)
                .chain([layout.default_col_width]);
            assert!(
                rows.into_iter().all(|h| (0.0..=TALLEST).contains(&h)),
                "{size}"
            );
            assert!(
                cols.into_iter().all(|w| (0.0..=WIDEST).contains(&w)),
                "{size}"
            );
            assert!((1.0..=512.0).contains(&layout.max_digit_width));
            assert!(layout.default_col_width_px <= 2048);
            assert!(layout.zoom.is_none_or(|z| (10..=400).contains(&z)));
        }
    }

    #[test]
    fn an_ordinary_layout_stays_as_it_is() {
        let before = r#"<sheetViews><sheetView zoomScale="85"/></sheetViews><sheetFormatPr defaultColWidth="9.140625" defaultRowHeight="15"/><cols><col min="1" max="1" width="255" customWidth="1"/><col min="2" max="3" width="0" hidden="1"/></cols>"#;
        let row = format!(
            r#"<row r="1" ht="409.5" customHeight="1">{}</row>"#,
            text_cell("A1", 1, "=-")
        );
        let layout = layout_of(before, &row);
        let mut tamed = layout.clone();
        tame(&mut tamed);
        assert_eq!(tamed, layout);
    }

    #[test]
    fn every_kind_of_cell_counts() {
        let long = "9".repeat(1300);
        for (kind, end) in [("e", CUT), ("str", CUT)] {
            let row = format!(
                r#"<row>{}</row>"#,
                format!(r#"<c t="{kind}"><v>{long}</v></c>"#).repeat(16)
            );
            let cut = fitted(tile("", &row.repeat(64)), &Sheet::default()).unwrap();
            let cut = decode_tile(&cut).unwrap();
            assert!(chars(&cut) < 100_000, "{}", chars(&cut));
            assert!(cut.cells[0].text.as_ref().unwrap().ends_with(end));
        }
    }

    #[test]
    fn a_number_is_never_cut_to_another() {
        let row = format!("<row>{}</row>", r#"<c s="4"><v>7</v></c>"#.repeat(16));
        let (tile, sheet) = tile_and_sheet("", &row.repeat(64), "");
        let cut = decode_tile(&fitted(tile, &sheet).unwrap()).unwrap();
        assert!(
            cut.cells
                .iter()
                .all(|c| c.text.as_deref() == Some(NO_NUMBER))
        );
    }

    #[test]
    fn a_filtered_sheet_keeps_the_texts_of_the_rows_it_shows() {
        let row = |r: u32| {
            let hidden = if r % 32 == 1 { "" } else { r#" hidden="1""# };
            let cell = r#"<c t="inlineStr"><is><t>LONG</t></is></c>"#
                .replace("LONG", &format!("{r} {}", "name ".repeat(8)));
            format!(r#"<row r="{r}"{hidden}>{}</row>"#, cell.repeat(16))
        };
        let rows: String = (1..=64).map(row).collect();
        let (tile, sheet) = tile_and_sheet("", &rows, "");
        assert_eq!(fitted(tile.clone(), &sheet).unwrap(), tile);
    }
}
