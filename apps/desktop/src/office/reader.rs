//! The office reader: a process of its own for each open file.
//!
//! An attachment is hostile until proven otherwise, and the session of
//! `amba-office-session` can neither be cancelled nor given a deadline once it
//! reads. In its own process it can always be stopped: the shell kills it when
//! a question takes too long and when the window closes, which also gives the
//! memory back at once.
//!
//! The questions are [`Ask`], and all of them are reads. The session gets no
//! revision store either, without which it refuses to write.

use std::collections::HashMap;
use std::io::{self, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use amba_office::fonts::METRIC_COMPATIBLE_TTFS;
use amba_office::numfmt::Locale;
use amba_office::text::FontLibrary;
use amba_office::xlsx::sort::current_region;
use amba_office::xlsx::tile_codec::mark_other_version;
use amba_office::xlsx::view::{SheetKind, SheetState};
use amba_office_session::deck_text::TextTarget;
use amba_office_session::document_text::{ParaTarget, Span, scope_of, within};
use amba_office_session::stats::{check_stats, selection_stats};
use amba_office_session::{
    Area, CellArea, Dir, DocumentEditError, DocumentStep, EventSink, FindAsk, FontSource,
    LayoutAsk, Limits, OpenError, Ports, Session, SessionError, SessionEvent, ShownLayout, Side,
    StepBy, StepFrom, Target, TileArea, Version,
};
use serde::{Deserialize, Serialize};

use super::check::{MAX_FILE_BYTES, check};
use super::failure::Failure;
use super::host::ARGUMENT;
use super::sandbox;
use super::tile_text::{Sheet, fitted, tame};
use super::wire::{self, Kind};

/// Questions answered at the same time.
const WORKERS: usize = 4;

/// Everything a page can ask. None of it changes a file.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "method",
    content = "args",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Ask {
    /// Debug builds only, for the test of the memory limit: uses this much memory, whatever the
    /// engine does with a file.
    #[cfg(debug_assertions)]
    Hold {
        megabytes: usize,
    },
    /// Debug builds only, for the test of the limits of an answer: one of this length.
    #[cfg(debug_assertions)]
    Long {
        bytes: usize,
    },
    /// Debug builds only, for the test of the sandbox: which of these the process can do.
    #[cfg(debug_assertions)]
    Reach {
        file: PathBuf,
        address: std::net::SocketAddr,
        program: PathBuf,
        given: i32,
    },
    /// Checks the file and says what it is. Asked first; nothing else is answered before.
    Open,
    FontFaces,
    Font {
        face: usize,
    },
    Tabs,
    Layout {
        sheet: Option<String>,
    },
    Tile {
        sheet: Option<String>,
        area: Block,
        locale: String,
        version: Option<String>,
    },
    Charts {
        sheet: Option<String>,
        locale: String,
    },
    Find {
        sheet: Option<String>,
        query: String,
        locale: String,
        page: FindPage,
    },
    FindCancel {
        search_id: String,
        release: bool,
    },
    Spills {
        sheet: String,
    },
    Links {
        sheet: String,
    },
    Region {
        sheet: String,
        row: u32,
        col: u32,
    },
    Stats {
        sheet: String,
        areas: Vec<CellArea>,
        locale: String,
    },
    WordLayout {
        markup: Option<bool>,
        lines: Option<bool>,
        first_pages: Option<u32>,
    },
    WordUpdate {
        base: String,
        base_partial: Option<bool>,
        markup: Option<bool>,
        lines: Option<bool>,
    },
    WordPage {
        page: u32,
        version: String,
        markup: Option<bool>,
        lines: Option<bool>,
    },
    WordHit {
        seen: String,
        at: Point,
        markup: Option<bool>,
    },
    WordStep {
        seen: String,
        step: Step,
        markup: Option<bool>,
    },
    WordFormat {
        range: Span,
        target: Option<ParaTarget>,
    },
    WordPageSetup {
        section: Option<usize>,
    },
    DeckLayout {
        locale: String,
    },
    DeckSlide {
        slide: u32,
        version: String,
        locale: String,
    },
    DeckLayouts,
    DeckChart {
        slide: usize,
        shape_id: u32,
    },
    DeckTable {
        slide: usize,
        shape_id: u32,
    },
    DeckFormat {
        slide: usize,
        shape_id: u32,
        cell: Option<(usize, usize)>,
        para: usize,
        from: usize,
        to: usize,
    },
}

/// A window of a sheet, from 0.
#[derive(Debug, Clone, Copy, Deserialize)]
struct Block {
    row: u32,
    col: u32,
    rows: u32,
    cols: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FindPage {
    from: Option<(u32, u32)>,
    limit: Option<usize>,
    search_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum AskArea {
    Text,
    HeadersAndFooters,
}

impl From<AskArea> for Area {
    fn from(area: AskArea) -> Area {
        match area {
            AskArea::Text => Area::Text,
            AskArea::HeadersAndFooters => Area::HeadersAndFooters,
        }
    }
}

/// A point of a page, from 0, in points.
#[derive(Debug, Clone, Copy, Deserialize)]
struct Point {
    page: u32,
    x: f32,
    y: f32,
    area: AskArea,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum AskSide {
    Before,
    After,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Place {
    paragraph: u32,
    offset: u32,
    side: AskSide,
    page: u32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum AskDir {
    Back,
    Forward,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum AskBy {
    Char,
    Word,
    Line,
    Page,
    LineEdge,
    StoryEdge,
    DocumentEdge,
    WordAt,
    ParagraphAt,
    Place,
}

/// Where a key takes the caret of a selection.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    from: Place,
    by: AskBy,
    dir: Option<AskDir>,
    goal_x: Option<f32>,
    distance: Option<f32>,
    area: AskArea,
}

impl Step {
    fn read(self) -> Result<DocumentStep, Failure> {
        let number = |v: Option<f32>| {
            v.filter(|v| v.is_finite())
                .ok_or_else(|| Failure::invalid("bad_question", "this step needs a number"))
        };
        let by = match self.by {
            AskBy::Char => StepBy::Char,
            AskBy::Word => StepBy::Word,
            AskBy::Line => StepBy::Line {
                goal_x: number(self.goal_x)?,
            },
            AskBy::Page => StepBy::Page {
                goal_x: number(self.goal_x)?,
                distance: number(self.distance)?,
            },
            AskBy::LineEdge => StepBy::LineEdge,
            AskBy::StoryEdge => StepBy::StoryEdge,
            AskBy::DocumentEdge => StepBy::DocumentEdge,
            AskBy::WordAt => StepBy::WordAt,
            AskBy::ParagraphAt => StepBy::ParagraphAt,
            AskBy::Place => StepBy::Place,
        };
        Ok(DocumentStep {
            from: StepFrom {
                paragraph: self.from.paragraph,
                offset: self.from.offset,
                side: match self.from.side {
                    AskSide::Before => Side::Before,
                    AskSide::After => Side::After,
                },
                page: self.from.page,
            },
            by,
            dir: match self.dir {
                Some(AskDir::Back) => Dir::Back,
                Some(AskDir::Forward) | None => Dir::Forward,
            },
            area: self.area.into(),
        })
    }
}

impl From<SessionError> for Failure {
    fn from(e: SessionError) -> Failure {
        let message = e.to_string();
        match e {
            SessionError::Conflict { current, .. } => Failure {
                current_version: current.map(|v| v.to_string()),
                ..Failure::new("conflict", "conflict", message)
            },
            SessionError::Busy { .. } => Failure::new("busy", "busy", message),
            SessionError::Invalid { code, .. } => Failure::invalid(&code, message),
            SessionError::NotFound => Failure::failed("not_found", message),
            SessionError::Open(OpenError::Locked(_) | OpenError::LockedPackage) => {
                Failure::invalid("password", message)
            }
            SessionError::Open(e) => Failure::failed(e.code().unwrap_or("corrupt"), message),
            SessionError::Cancelled => Failure::failed("cancelled", message),
            _ => Failure::failed("internal", message),
        }
    }
}

impl From<DocumentEditError> for Failure {
    fn from(e: DocumentEditError) -> Failure {
        match e {
            DocumentEditError::Session(e) => e.into(),
            e => Failure::new("refused", "refused", e.to_string()),
        }
    }
}

/// The families of [`METRIC_COMPATIBLE_TTFS`], four faces each, in its order.
const FAMILIES: [&str; 5] = [
    "Carlito",
    "Caladea",
    "Liberation Sans",
    "Liberation Serif",
    "Liberation Mono",
];

/// A font the page can load to draw text as it was measured.
#[derive(Debug, Serialize)]
struct Face {
    face: usize,
    family: &'static str,
    weight: u16,
    italic: bool,
}

fn faces() -> Vec<Face> {
    (0..METRIC_COMPATIBLE_TTFS.len())
        .filter_map(|face| {
            Some(Face {
                face,
                family: FAMILIES.get(face / 4)?,
                // Regular, bold, italic, bold italic.
                weight: if face % 2 == 1 { 700 } else { 400 },
                italic: face % 4 >= 2,
            })
        })
        .collect()
}

/// The fonts that lay out documents and charts, loaded when first needed.
#[derive(Default)]
struct Fonts(OnceLock<FontLibrary>);

impl FontSource for Fonts {
    fn fonts(&self) -> &FontLibrary {
        self.0.get_or_init(|| {
            let mut fonts = FontLibrary::bundled();
            // For letters a font lacks, such as those of Vietnamese in the one for Cambria, and
            // for fonts nothing is known of. The engine's own choice, Noto Sans, is not built in.
            fonts.set_fallback(&["Liberation Sans"]);
            fonts
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Tab {
    name: String,
    state: SheetState,
    /// Left out: the trial shows no tab colours.
    tab_color: Option<String>,
    chart: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Tabs {
    file_version: String,
    sheets: Vec<Tab>,
    active_tab: usize,
}

/// Cell links read of one sheet; those after it are shown as text.
const MAX_LINKS: usize = 20_000;

/// A link over a block of cells, from 0: a web address or a place in the file.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    row: u32,
    col: u32,
    last_row: u32,
    last_col: u32,
    url: Option<String>,
    location: Option<String>,
}

/// A large sheet is first answered from its head; this says that the rest was read. The page asks
/// for the layout then, as for any other.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SheetComplete {
    sheet_index: u32,
    file_version: String,
    error: Option<String>,
}

/// What a message of the engine may be long: it can hold text of the file.
const MESSAGE: usize = 1000;

fn short(mut message: String) -> String {
    if let Some((at, _)) = message.char_indices().nth(MESSAGE) {
        message.truncate(at);
    }
    message
}

enum Answer {
    Json(String),
    Bytes(Vec<u8>),
}

fn json(value: &impl Serialize) -> Result<Answer, Failure> {
    serde_json::to_string(value)
        .map(Answer::Json)
        .map_err(|e| Failure::failed("internal", e.to_string()))
}

/// Where frames go. One at a time, whichever thread has one.
#[derive(Clone)]
struct Out(Arc<Mutex<io::Stdout>>);

impl Out {
    fn send(&self, kind: Kind, id: u64, payload: &[u8]) {
        let sent = self.0.lock().map(|mut out| {
            wire::write(&mut *out, kind, id, payload)?;
            out.flush()
        });
        // Nobody reads any more: the window has closed.
        if !matches!(sent, Ok(Ok(()))) {
            std::process::exit(0);
        }
    }
}

impl EventSink for Out {
    fn emit(&self, event: SessionEvent) {
        let SessionEvent::SheetReady {
            version,
            sheet,
            layout,
            ..
        } = event
        else {
            return;
        };
        let done = SheetComplete {
            sheet_index: sheet,
            file_version: version.to_string(),
            error: layout.err().map(|e| short(e.to_string())),
        };
        if let Ok(done) = serde_json::to_vec(&done) {
            self.send(Kind::Event, 0, &done);
        }
    }
}

struct Reader {
    file: Target,
    session: Session,
    /// The file passed [`check`].
    open: OnceLock<()>,
    /// What the layouts said of the sheets. To ask the workbook would wait for the whole sheet.
    sheets: Mutex<HashMap<String, Arc<Sheet>>>,
}

impl Reader {
    fn new(path: PathBuf, out: Out) -> Reader {
        // No revision store: every write is refused.
        let ports = Ports::new(Fonts::default()).with_events(Arc::new(out));
        let limits = Limits::default()
            .with_workbook_bytes(MAX_FILE_BYTES)
            .with_document_bytes(MAX_FILE_BYTES)
            .with_deck_bytes(MAX_FILE_BYTES);
        Reader {
            file: Target::without_revisions(path),
            session: Session::new(ports, limits),
            open: OnceLock::new(),
            sheets: Mutex::default(),
        }
    }

    fn answer(&self, ask: Ask) -> Result<Answer, Failure> {
        let (t, s) = (&self.file, &self.session);
        match ask {
            #[cfg(debug_assertions)]
            Ask::Hold { megabytes } => {
                // Written to, or the system would not count it; in pieces, as a file takes it.
                let held: Vec<Vec<u8>> =
                    (0..megabytes).map(|n| vec![n as u8 | 1; 1 << 20]).collect();
                json(&std::hint::black_box(&held).len())
            }
            #[cfg(debug_assertions)]
            Ask::Long { bytes } => Ok(Answer::Bytes(vec![7; bytes])),
            #[cfg(debug_assertions)]
            Ask::Reach {
                file,
                address,
                program,
                given,
            } => json(&reach(&t.path, &file, address, &program, given)),
            Ask::Open => {
                let checked = check(&t.path)?;
                let _ = self.open.set(());
                json(&checked)
            }
            Ask::FontFaces => json(&faces()),
            Ask::Font { face } => {
                let font = METRIC_COMPATIBLE_TTFS.get(face);
                let font = font.ok_or_else(|| Failure::invalid("no_font", "no such font"))?;
                Ok(Answer::Bytes(font.to_vec()))
            }
            _ if self.open.get().is_none() => {
                Err(Failure::invalid("not_open", "the file was not checked"))
            }
            Ask::Tabs => json(&self.tabs()?),
            Ask::Layout { sheet } => {
                let mut info = s.layout(t, sheet.as_deref().into())?;
                tame(&mut info.layout);
                if let (Some(sheet), Ok(mut sheets)) = (sheet, self.sheets.lock()) {
                    sheets.insert(sheet, Arc::new(Sheet::from(&info.layout)));
                }
                json(&info)
            }
            Ask::Tile {
                sheet,
                area,
                locale,
                version,
            } => self.tile(sheet.as_deref(), area, &locale, version),
            Ask::Charts { sheet, locale } => {
                json(&*s.charts(t, sheet.as_deref().into(), Locale::from_tag(&locale))?)
            }
            Ask::Find {
                sheet,
                query,
                locale,
                page,
            } => {
                let mut ask = FindAsk::new(&query, Locale::from_tag(&locale));
                if let Some(limit) = page.limit {
                    ask = ask.page(page.from.unwrap_or_default(), limit);
                }
                if let Some(id) = &page.search_id {
                    ask = ask.in_search(id);
                }
                json(&s.find(t, sheet.as_deref().into(), &ask)?)
            }
            Ask::FindCancel { search_id, release } => {
                s.cancel_find(&search_id, release);
                json(&())
            }
            Ask::Spills { sheet } => json(&s.spill_ranges(t, &sheet)?),
            Ask::Links { sheet } => json(&self.links(&sheet)?),
            Ask::Region { sheet, row, col } => json(&self.region(&sheet, row, col)?),
            Ask::Stats {
                sheet,
                areas,
                locale,
            } => {
                check_stats(&areas)?;
                let locale = Locale::from_tag(&locale);
                json(&selection_stats(&*s.workbook(t)?, &sheet, &areas, locale)?)
            }
            Ask::WordLayout {
                markup,
                lines,
                first_pages,
            } => {
                let mut ask = LayoutAsk::new(markup.unwrap_or_default()).with_updates();
                if lines.unwrap_or_default() {
                    ask = ask.with_lines();
                }
                if let Some(pages) = first_pages {
                    ask = ask.first(pages);
                }
                json(&s.document_layout(t, &ask)?)
            }
            Ask::WordUpdate {
                base,
                base_partial,
                markup,
                lines,
            } => {
                let mut held = ShownLayout::new(base.as_str(), markup.unwrap_or_default())
                    .partial(base_partial.unwrap_or_default());
                if lines.unwrap_or_default() {
                    held = held.with_lines();
                }
                json(&s.document_update(t, &held)?)
            }
            Ask::WordPage {
                page,
                version,
                markup,
                lines,
            } => {
                let held = ShownLayout::new(version.as_str(), markup.unwrap_or_default());
                let page = if lines.unwrap_or_default() {
                    s.document_page_with_links(t, page, &held)
                } else {
                    s.document_page(t, page, &held)
                };
                Ok(Answer::Bytes(page?.into_bytes()))
            }
            Ask::WordHit { seen, at, markup } => {
                if !(at.x.is_finite() && at.y.is_finite()) {
                    return Err(Failure::invalid("bad_question", "not a point"));
                }
                let held = seen_layout(&seen, markup)?;
                json(&s.document_hit(t, &held, (at.page, at.x, at.y), at.area.into())?)
            }
            Ask::WordStep { seen, step, markup } => {
                let held = seen_layout(&seen, markup)?;
                json(&s.document_step(t, &held, &step.read()?)?)
            }
            Ask::WordFormat { range, target } => json(&within(&scope_of(&target), || {
                s.document_format(t, &range)
            })?),
            Ask::WordPageSetup { section } => json(&s.document_page_setup(t, section)?),
            Ask::DeckLayout { locale } => json(&s.deck_layout_with_lines(t, &locale)?),
            Ask::DeckSlide {
                slide,
                version,
                locale,
            } => Ok(Answer::Bytes(s.deck_slide(
                t,
                slide,
                &Version::from(version.as_str()),
                &locale,
            )?)),
            Ask::DeckLayouts => json(&s.slide_layouts(t)?),
            Ask::DeckChart { slide, shape_id } => json(&s.slide_chart(t, slide, shape_id)?),
            Ask::DeckTable { slide, shape_id } => json(&s.slide_table(t, slide, shape_id)?),
            Ask::DeckFormat {
                slide,
                shape_id,
                cell,
                para,
                from,
                to,
            } => {
                let at = TextTarget {
                    slide,
                    shape_id,
                    cell,
                    para,
                };
                json(&s.slide_format(t, &at, (from, to))?)
            }
        }
    }

    /// The links of a sheet's cells, in the order of the file.
    fn links(&self, sheet: &str) -> Result<Vec<Link>, Failure> {
        let workbook = self.session.workbook(&self.file)?;
        let sheet = workbook
            .sheet(sheet)
            .map_err(|e| Failure::invalid("no_sheet", e.to_string()))?;
        let link = |h: &amba_office::xlsx::view::Hyperlink| Link {
            row: h.range.first_row,
            col: h.range.first_col,
            last_row: h.range.last_row,
            last_col: h.range.last_col,
            url: h.url.clone(),
            location: h.location.clone(),
        };
        Ok(sheet
            .hyperlinks()
            .iter()
            .take(MAX_LINKS)
            .map(link)
            .collect())
    }

    fn tabs(&self) -> Result<Tabs, Failure> {
        let version = Version::of_file(&self.file.path)
            .map_err(|e| Failure::failed("not_found", e.to_string()))?;
        let workbook = self.session.workbook(&self.file)?;
        let sheets = workbook.sheets().iter().map(|s| Tab {
            name: s.name.clone(),
            state: s.state,
            tab_color: None,
            chart: s.kind != SheetKind::Worksheet,
        });
        Ok(Tabs {
            file_version: version.to_string(),
            sheets: sheets.collect(),
            active_tab: workbook.active_tab(),
        })
    }

    fn tile(
        &self,
        sheet: Option<&str>,
        area: Block,
        locale: &str,
        version: Option<String>,
    ) -> Result<Answer, Failure> {
        let area = TileArea {
            row: area.row,
            col: area.col,
            rows: area.rows,
            cols: area.cols,
        };
        let version = version.map(Version::from);
        let read = |version: Option<&Version>| {
            let locale = Locale::from_tag(locale);
            self.session
                .tile(&self.file, sheet.into(), area, locale, version)
        };
        let tile = match read(version.as_ref()) {
            Err(SessionError::Conflict { .. }) => {
                let mut bytes = read(None)?;
                mark_other_version(&mut bytes);
                bytes
            }
            read => read?,
        };
        let known = sheet.and_then(|sheet| self.sheets.lock().ok()?.get(sheet).cloned());
        fitted(tile, &known.unwrap_or_default())
            .map(Answer::Bytes)
            .ok_or_else(|| Failure::failed("internal", "not a tile"))
    }

    /// The filled cells around a cell: what "select all" takes first.
    fn region(&self, sheet: &str, row: u32, col: u32) -> Result<CellArea, Failure> {
        let workbook = self.session.workbook(&self.file)?;
        let sheet = workbook
            .sheet(sheet)
            .map_err(|e| Failure::invalid("no_sheet", e))?;
        let Some(used) = sheet.value_range() else {
            return Ok(CellArea {
                first_row: row,
                first_col: col,
                last_row: row,
                last_col: col,
            });
        };
        let filled = |row: u32, col: u32| {
            sheet
                .cell(row, col)
                .is_some_and(|c| !c.value.is_empty() || c.formula.is_some())
        };
        let (last_row, last_col) = (used.last_row.max(row), used.last_col.max(col));
        let r = current_region(filled, row, col, last_row, last_col);
        Ok(CellArea {
            first_row: r.first_row,
            first_col: r.first_col,
            last_row: r.last_row,
            last_col: r.last_col,
        })
    }
}

/// What of all this works: reading the own file, reading and writing another, making one, writing
/// the own, listing a folder, a connection and a program.
#[cfg(debug_assertions)]
fn reach(
    own: &std::path::Path,
    other: &std::path::Path,
    address: std::net::SocketAddr,
    program: &std::path::Path,
    given: i32,
) -> Vec<&'static str> {
    let write = |file: &std::path::Path| std::fs::OpenOptions::new().append(true).open(file);
    let made = other.with_extension("made");
    let folder = other.parent().unwrap_or(other);
    let mut can = Vec::new();
    for (what, works) in [
        ("read its file", std::fs::read(own).is_ok()),
        ("read another", std::fs::read(other).is_ok()),
        ("write another", write(other).is_ok()),
        ("make one", std::fs::write(made, "x").is_ok()),
        ("write its file", write(own).is_ok()),
        ("list a folder", std::fs::read_dir(folder).is_ok()),
        ("connect", std::net::TcpStream::connect(address).is_ok()),
        ("use what the app has open", sandbox::holds(given)),
        ("run", std::process::Command::new(program).status().is_ok()),
    ] {
        if works {
            can.push(what);
        }
    }
    can
}

/// A place is of one layout: a version alone does not say of which.
fn seen_layout(seen: &str, markup: Option<bool>) -> Result<ShownLayout, Failure> {
    let held = ShownLayout::new(seen, markup.unwrap_or_default());
    if held.generation.is_none() {
        return Err(SessionError::conflict(None, "the question names no layout").into());
    }
    Ok(held)
}

/// A question, and how long its answer may be.
struct Question {
    id: u64,
    ask: Result<Ask, String>,
    longest: u32,
}

impl Question {
    fn read(frame: &wire::Frame) -> Question {
        #[derive(Deserialize)]
        struct Named {
            method: String,
        }
        let named = serde_json::from_slice::<Named>(&frame.payload);
        Question {
            id: frame.id,
            ask: serde_json::from_slice(&frame.payload).map_err(|e| e.to_string()),
            longest: named.map_or(0, |n| wire::longest(&n.method)),
        }
    }
}

fn respond(reader: &Reader, out: &Out, question: Question) {
    let Question { id, ask, longest } = question;
    let answer = ask
        .map_err(|e| Failure::invalid("bad_question", e))
        .and_then(|ask| reader.answer(ask))
        .and_then(|answer| {
            let length = match &answer {
                Answer::Json(text) => text.len(),
                Answer::Bytes(bytes) => bytes.len(),
            };
            if length > longest as usize {
                let why = "there is more here than is shown";
                return Err(Failure::failed("too_large", why));
            }
            Ok(answer)
        });
    match answer {
        Ok(Answer::Json(text)) => out.send(Kind::Json, id, text.as_bytes()),
        Ok(Answer::Bytes(bytes)) => out.send(Kind::Bytes, id, &bytes),
        Err(mut why) => {
            why.message = short(why.message);
            let why = serde_json::to_vec(&why).unwrap_or_else(|_| b"{}".to_vec());
            out.send(Kind::Error, id, &why);
        }
    }
}

/// Answers questions from standard input until it ends.
fn serve(path: PathBuf) {
    let out = Out(Arc::new(Mutex::new(io::stdout())));
    let reader = Arc::new(Reader::new(path, out.clone()));
    let (work, queue) = mpsc::channel::<Question>();
    let queue = Arc::new(Mutex::new(queue));
    for _ in 0..WORKERS {
        let (reader, out, queue) = (Arc::clone(&reader), out.clone(), Arc::clone(&queue));
        // A deeply nested file must not overflow the stack of a small thread.
        let _ = std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(move || {
                loop {
                    let next = queue.lock().map(|q| q.recv());
                    let Ok(Ok(question)) = next else { return };
                    respond(&reader, &out, question);
                }
            });
    }
    let mut from = BufReader::new(io::stdin());
    while let Ok(Some(frame)) = wire::read(&mut from, |_, _| wire::SMALL) {
        let question = Question::read(&frame);
        // At once: every worker may be busy with the very search it stops.
        if matches!(question.ask, Ok(Ask::FindCancel { .. })) {
            respond(&reader, &out, question);
        } else if work.send(question).is_err() {
            break;
        }
    }
}

/// Runs the reader when this process was started as one. Called before anything else of the
/// app, which such a process must not start.
pub fn run_if_asked() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != ARGUMENT) {
        return false;
    }
    // The app may have files and connections open that a process it starts gets as well.
    sandbox::let_go();
    // Without the sandbox the file is not read; the shell sees that the reader has gone.
    let file = args.next().map(PathBuf::from);
    if let Some(Ok(file)) = file.map(|file| sandbox::enter(&file)) {
        serve(file);
    }
    // Not a return: a thread may still read.
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_question_is_a_read() {
        for method in [
            "editCells",
            "wordEdit",
            "deckEdit",
            "undo",
            "save",
            "exportPdf",
        ] {
            let ask = format!(r#"{{"method":"{method}","args":{{}}}}"#);
            assert!(serde_json::from_str::<Ask>(&ask).is_err(), "{method}");
        }
        let ask = r#"{"method":"wordLayout","args":{"markup":false,"firstPages":2}}"#;
        assert!(serde_json::from_str::<Ask>(ask).is_ok());
        assert!(serde_json::from_str::<Ask>(r#"{"method":"open"}"#).is_ok());
    }
}
