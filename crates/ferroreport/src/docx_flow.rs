//! Word export that flows as text (`ferroreport.export.docx.flow`): instead of a table per page
//! laid out like JasperReports' exporter, each page is read top to bottom and written as a
//! document a person would write in Word.
//!
//! - A text alone on its line is a paragraph, or several, one per line of the text. Texts
//!   tagged `h1` to `h6` (`net.sf.jasperreports.export.accessibility.tag`) take Word's
//!   heading styles (*Heading 1* to *Heading 6*), so the navigation pane and a table of
//!   contents find them.
//! - Lines that start with a bullet or a number (as HTML lists are exported), and texts with
//!   the property `ferroreport.export.docx.list`, are items of Word lists.
//! - Runs of lines with the same two or more columns are Word tables, as wide as the report's
//!   columns, with their first row repeated on each page when it is a heading (texts tagged
//!   `th`, or a bold row over rows that are not). A table that goes on over the next page of
//!   the report goes on in the same Word table, without the repeated heading row.
//! - Other texts on one line are one paragraph, separated by tab stops where they start.
//! - Images, charts and barcodes are pictures in their own paragraph.
//!
//! Lines, rectangles and frames draw nothing of their own. Pages are written as they are
//! filled; Word breaks the text into pages itself.
//!
//! @author Cristian Encarnacion

use crate::docx::{border, chart_drawing, drawing, fit, hex, rel_id, run_props, twips, MAX_PAGE_TWIPS, PICTURE_SCALE};
use crate::fonts::FontSet;
use crate::grid::{self, Node, What};
use crate::model::{HAlign, Pen, VAlign};
use crate::office::{self, Block, ListKind, OfficeSettings, TextLine};
use crate::ooxml::Media;
use crate::print::{CellInfo, PrintItem, Shape};
use crate::xlsx::escape;
use crate::zip::ZipStream;
use std::fmt::Write as _;

fn io(e: std::io::Error) -> crate::Error {
    crate::Error::Io(e.to_string())
}

/// Word's paragraph style of body text.
const NORMAL_STYLE: &str = "Normal";
/// Word's paragraph style of list items.
const LIST_STYLE: &str = "ListParagraph";
/// The style of the tables.
const TABLE_STYLE: &str = "TableGrid";
/// The prefix of Word's heading styles (`Heading1`...).
const HEADING_STYLE: &str = "Heading";
/// The deepest heading level Word has a style for.
const MAX_HEADING: u8 = 6;
/// The heading levels the table of contents lists.
const TOC_LEVELS: &str = "1-3";
/// The margins of the page when the report gives no room (points).
const MIN_MARGIN: f32 = 18.0;
/// The top and bottom margins of the page (points).
const VERTICAL_MARGIN: f32 = 36.0;
/// The most space kept above a paragraph from the report's layout (points).
const MAX_SPACE_BEFORE: f32 = 24.0;
/// How far a text must start right of the margin to be indented (points).
const INDENT_THRESHOLD: f32 = 2.0;
/// The `numId` of the first list (the ones before it are not used).
const FIRST_LIST: usize = 1;
/// The abstract numbering of bullets and of numbers.
const BULLET_ABSTRACT: usize = 0;
const NUMBER_ABSTRACT: usize = 1;
/// How deep lists go.
const LIST_LEVELS: usize = 3;
/// The indent of each list level (twips) and of the bullet or number before it.
const LIST_INDENT: i32 = 720;
const LIST_HANGING: i32 = 360;
/// Characters that start the items of bulleted lists.
const BULLETS: &[char] = &['\u{2022}', '\u{25E6}', '\u{25AA}', '\u{2023}', '\u{00B7}', '-', '*'];

/// A table being written, which the next page may go on with.
struct OpenTable {
    columns: Vec<(f32, f32)>,
    /// The texts of its heading rows, to leave them out where a page repeats them.
    header: Vec<Vec<String>>,
}

/// Writes a flowing Word document page by page.
pub(crate) struct FlowStream<W: std::io::Write> {
    zip: ZipStream<W>,
    page_width: f32,
    page_height: f32,
    title: String,
    toc: bool,
    media: Media,
    drawings: usize,
    /// The list instances so far, each a `<w:num>` (from [`FIRST_LIST`]).
    lists: Vec<ListKind>,
    /// The list being written, its kind and its `numId`.
    list: Option<(ListKind, usize)>,
    open: Option<OpenTable>,
    /// Where the content starts and ends across the page (points), for the margins.
    left: f32,
    right: f32,
    /// The bottom of what was written last on the page (points), for the space above the next.
    last_bottom: Option<f32>,
    started: bool,
    buf: String,
}

impl<W: std::io::Write> FlowStream<W> {
    pub(crate) fn new(
        out: W,
        title: &str,
        page_width: f32,
        page_height: f32,
        office: &OfficeSettings,
    ) -> crate::Result<FlowStream<W>> {
        let mut zip = ZipStream::new(out);
        zip.begin("word/document.xml").map_err(io)?;
        zip.write(crate::docx::DOCUMENT_HEAD.as_bytes()).map_err(io)?;
        Ok(FlowStream {
            zip,
            page_width,
            page_height,
            title: title.to_string(),
            toc: office.docx_toc,
            media: Media::default(),
            drawings: 0,
            lists: Vec::new(),
            list: None,
            open: None,
            left: f32::INFINITY,
            right: 0.0,
            last_bottom: None,
            started: false,
            buf: String::new(),
        })
    }

    /// Ends the document and writes the rest of the package.
    pub(crate) fn finish(mut self) -> crate::Result<W> {
        let mut out = std::mem::take(&mut self.buf);
        out.clear();
        if !self.started && self.toc {
            toc(&mut out);
        }
        self.close_table(&mut out);
        let (left, right) = self.margins();
        let (w, h) = (twips(self.page_width).min(MAX_PAGE_TWIPS), twips(self.page_height).min(MAX_PAGE_TWIPS));
        let orient = if self.page_width > self.page_height { "landscape" } else { "portrait" };
        let v = twips(VERTICAL_MARGIN);
        let _ = write!(
            out,
            "  <w:p/>\n  <w:sectPr>\n   <w:pgSz w:w=\"{w}\" w:h=\"{h}\" w:orient=\"{orient}\"/>\n   <w:pgMar w:top=\"{v}\" w:right=\"{}\" w:bottom=\"{v}\" w:left=\"{}\" w:header=\"{v}\" w:footer=\"{v}\" w:gutter=\"0\"/>\n  </w:sectPr>\n </w:body>\n</w:document>\n",
            twips(right),
            twips(left)
        );
        self.zip.write(out.as_bytes()).map_err(io)?;
        self.zip.end().map_err(io)?;

        let mut rels = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\n <Relationship Id=\"rIdSettings\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>\n <Relationship Id=\"rIdNumbering\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>\n",
        );
        for name in &self.media.names {
            let _ = writeln!(
                rels,
                " <Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{name}\"/>",
                rel_id(name)
            );
        }
        for n in 1..=self.media.charts.len() {
            let _ = writeln!(
                rels,
                " <Relationship Id=\"{}\" Type=\"{}\" Target=\"charts/chart{n}.xml\"/>",
                crate::ooxml::chart_rel_id(n),
                crate::ooxml::chart::CHART_REL
            );
        }
        rels.push_str("</Relationships>\n");
        self.zip.add("word/_rels/document.xml.rels", rels.as_bytes()).map_err(io)?;
        for (name, bytes) in std::mem::take(&mut self.media.pending) {
            self.zip.add(&format!("word/media/{name}"), &bytes).map_err(io)?;
        }
        self.zip.add("word/styles.xml", styles().as_bytes()).map_err(io)?;
        self.zip.add("word/numbering.xml", numbering(&self.lists).as_bytes()).map_err(io)?;
        let settings = if self.toc { SETTINGS.replace("{update}", UPDATE_FIELDS) } else { SETTINGS.replace("{update}", "") };
        self.zip.add("word/settings.xml", settings.as_bytes()).map_err(io)?;
        self.media.write_charts(&mut self.zip, "word")?;
        let types = CONTENT_TYPES.replace("</Types>", &format!("{}</Types>", self.media.chart_types("word")));
        self.zip.add("[Content_Types].xml", types.as_bytes()).map_err(io)?;
        self.zip.add("_rels/.rels", crate::ooxml::root_rels("word/document.xml").as_bytes()).map_err(io)?;
        self.zip.add("docProps/core.xml", crate::ooxml::core_xml(&self.title).as_bytes()).map_err(io)?;
        self.zip.add("docProps/app.xml", crate::ooxml::APP.as_bytes()).map_err(io)?;
        self.zip.finish().map_err(io)
    }

    /// The left and right margins: where the content starts, and the room right of it.
    fn margins(&self) -> (f32, f32) {
        if !self.left.is_finite() {
            return (MIN_MARGIN.max(VERTICAL_MARGIN), MIN_MARGIN.max(VERTICAL_MARGIN));
        }
        let left = self.left.max(MIN_MARGIN);
        let right = (self.page_width - self.right).max(MIN_MARGIN);
        (left, right)
    }

    fn close_table(&mut self, out: &mut String) {
        if self.open.take().is_some() {
            out.push_str("  </w:tbl>\n");
            // Two tables in a row would be one in Word.
            out.push_str("  <w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:p>\n");
        }
    }

    fn page_xml(&mut self, items: &[PrintItem], fonts: &FontSet) {
        let nodes = grid::nodes(items);
        let mut texts = Vec::new();
        let mut pictures = Vec::new();
        collect(&nodes, &mut texts, &mut pictures);
        for t in &texts {
            self.left = self.left.min(t.x);
            self.right = self.right.max(t.x + t.w);
        }
        let mut out = std::mem::take(&mut self.buf);
        out.clear();
        if !self.started && self.toc {
            toc(&mut out);
        }
        self.started = true;
        self.last_bottom = None;
        let left = self.margins().0;
        let mut blocks = office::blocks(office::lines(texts)).into_iter().peekable();
        let mut pictures = pictures.into_iter().peekable();
        loop {
            let next_block = blocks.peek().map(block_top);
            let next_picture = pictures.peek().map(|n| n.y as f32);
            match (next_block, next_picture) {
                (None, None) => break,
                (Some(b), Some(p)) if p < b => {
                    let node = pictures.next().expect("a picture");
                    self.picture(&mut out, node, fonts, left);
                }
                (None, Some(_)) => {
                    let node = pictures.next().expect("a picture");
                    self.picture(&mut out, node, fonts, left);
                }
                _ => {
                    let block = blocks.next().expect("a block");
                    self.block(&mut out, block, left);
                }
            }
        }
        self.buf = out;
    }

    fn space_before(&mut self, top: f32, bottom: f32) -> f32 {
        let space = match self.last_bottom {
            Some(b) => (top - b).clamp(0.0, MAX_SPACE_BEFORE),
            None => 0.0,
        };
        self.last_bottom = Some(bottom);
        space
    }

    fn picture(&mut self, out: &mut String, node: &Node<'_>, fonts: &FontSet, left: f32) {
        let What::Shape(e, _, drawn) = &node.what else { return };
        let (w, h) = (e.w, e.h);
        let alt = crate::ooxml::alt_of(e, drawn);
        if let Some(chart) = crate::ooxml::native_chart(e, drawn).filter(|_| w > 0.0 && h > 0.0) {
            let n = self.media.chart(&chart);
            self.close_table(out);
            self.list = None;
            let before = self.space_before(e.y, e.y + e.h);
            out.push_str("  <w:p><w:pPr>");
            let _ = write!(out, "<w:pStyle w:val=\"{NORMAL_STYLE}\"/><w:spacing w:before=\"{}\" w:after=\"0\"/>", twips(before));
            indent(out, e.x - left, 0);
            out.push_str("</w:pPr><w:r>");
            self.drawings += 1;
            chart_drawing(out, n, self.drawings, w, h, alt.as_deref());
            out.push_str("</w:r></w:p>\n");
            return;
        }
        let picture = match &e.shape {
            Shape::Image { data: Some(data), .. } => self.media.image(data).map(|n| (n, fit(data, &e.shape, w, h))),
            Shape::Picture { .. } if w > 0.0 && h > 0.0 => {
                crate::raster::render_png(drawn, fonts, [e.x, e.y, w, h], PICTURE_SCALE).map(|png| (self.media.png(png), (w, h)))
            }
            _ => None,
        };
        let Some((name, (pw, ph))) = picture else { return };
        self.close_table(out);
        self.list = None;
        let before = self.space_before(e.y, e.y + e.h);
        out.push_str("  <w:p><w:pPr>");
        let _ = write!(out, "<w:pStyle w:val=\"{NORMAL_STYLE}\"/><w:spacing w:before=\"{}\" w:after=\"0\"/>", twips(before));
        indent(out, e.x - left, 0);
        if let Shape::Image { halign: HAlign::Center, .. } = e.shape {
            out.push_str("<w:jc w:val=\"center\"/>");
        }
        out.push_str("</w:pPr><w:r>");
        self.drawings += 1;
        drawing(out, &name, self.drawings, pw, ph, alt.as_deref());
        out.push_str("</w:r></w:p>\n");
    }

    fn block(&mut self, out: &mut String, block: Block<'_>, left: f32) {
        match block {
            Block::Table(run) => self.table(out, run, left),
            Block::Line(line) => {
                self.close_table(out);
                let before = self.space_before(line.top, line.bottom);
                if line.cells.len() == 1 {
                    self.text(out, line.cells[0], before, left);
                } else {
                    self.list = None;
                    tabbed(out, &line, before, left);
                }
            }
        }
    }

    /// The paragraphs of a text alone on its line.
    fn text(&mut self, out: &mut String, t: &CellInfo, before: f32, left: f32) {
        let heading = match t.tag {
            Some(crate::model::Tag::Heading(level)) => Some(level.clamp(1, MAX_HEADING)),
            _ => None,
        };
        let forced = t.hints.as_ref().and_then(|h| h.list);
        let mut first = true;
        for pieces in office::styled_lines(t) {
            // Among them the one before a list that starts the text (see `rich::export_lists`).
            if pieces.is_empty() {
                continue;
            }
            let (pieces, item) = list_item(pieces, forced);
            out.push_str("  <w:p><w:pPr>");
            let style = match (heading, item) {
                (Some(level), _) => format!("{HEADING_STYLE}{level}"),
                (None, Some(_)) => LIST_STYLE.to_string(),
                (None, None) => NORMAL_STYLE.to_string(),
            };
            let _ = write!(out, "<w:pStyle w:val=\"{style}\"/>");
            match item.filter(|_| heading.is_none()) {
                Some((kind, level)) => {
                    let id = self.list_id(kind);
                    let _ = write!(out, "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>");
                }
                None => self.list = None,
            }
            if first && before > 0.0 {
                let _ = write!(out, "<w:spacing w:before=\"{}\"/>", twips(before));
            }
            if item.is_none() {
                indent(out, t.x - left, 0);
            }
            jc(out, t.halign);
            out.push_str("</w:pPr>");
            runs(out, &pieces);
            out.push_str("</w:p>\n");
            first = false;
        }
    }

    /// The `numId` of the list an item of `kind` goes on: the list being written, or a new one.
    fn list_id(&mut self, kind: ListKind) -> usize {
        if let Some((k, id)) = self.list {
            if k == kind {
                return id;
            }
        }
        self.lists.push(kind);
        let id = self.lists.len() - 1 + FIRST_LIST;
        self.list = Some((kind, id));
        id
    }

    fn table(&mut self, out: &mut String, run: office::TableRun<'_>, left: f32) {
        self.list = None;
        let texts = |line: &TextLine<'_>| line.cells.iter().map(|c| c.text.clone()).collect::<Vec<_>>();
        let goes_on = self.open.as_ref().is_some_and(|open| {
            open.columns.len() == run.columns.len()
                && open.columns.iter().zip(&run.columns).all(|(a, b)| (a.0 - b.0).abs() <= 3.0)
        });
        let mut rows = run.rows.iter().enumerate().collect::<Vec<_>>();
        if goes_on {
            // Leave out the heading rows a page repeats: Word repeats its own.
            let header = &self.open.as_ref().expect("an open table").header;
            let repeated = rows.iter().zip(header).take_while(|((_, line), h)| texts(line) == **h).count();
            rows.drain(..repeated);
        } else {
            self.close_table(out);
            let widths = office::column_widths(&run.columns);
            let total: i32 = widths.iter().map(|w| twips(*w)).sum();
            let ind = twips((run.columns[0].0 - left).max(0.0));
            let _ = write!(
                out,
                "  <w:tbl>\n   <w:tblPr><w:tblStyle w:val=\"{TABLE_STYLE}\"/><w:tblW w:w=\"{total}\" w:type=\"dxa\"/><w:tblInd w:w=\"{ind}\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/><w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"0\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr>\n   <w:tblGrid>"
            );
            for w in &widths {
                let _ = write!(out, "<w:gridCol w:w=\"{}\"/>", twips(*w));
            }
            out.push_str("</w:tblGrid>\n");
            let header = run.rows.iter().take(run.header_rows).map(texts).collect();
            self.open = Some(OpenTable { columns: run.columns.clone(), header });
        }
        if let (Some(first), Some(last)) = (run.rows.first(), run.rows.last()) {
            self.last_bottom = Some(last.bottom.max(first.top));
        }
        let widths = office::column_widths(&self.open.as_ref().expect("an open table").columns);
        for (i, line) in rows {
            out.push_str("   <w:tr>");
            if i < run.header_rows && !goes_on {
                out.push_str("<w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>");
            } else {
                out.push_str("<w:trPr><w:cantSplit/></w:trPr>");
            }
            for (c, t) in line.cells.iter().enumerate() {
                cell(out, t, widths.get(c).copied().unwrap_or(t.w));
            }
            out.push_str("</w:tr>\n");
        }
    }
}

impl<W: std::io::Write> crate::fill::PageSink for FlowStream<W> {
    fn page(&mut self, page: crate::print::PrintPage, fonts: &FontSet) -> crate::Result<()> {
        self.page_xml(&page.items, fonts);
        let buf = std::mem::take(&mut self.buf);
        let r = self.zip.write(buf.as_bytes()).map_err(io);
        self.buf = buf;
        r
    }
}

/// Exports a filled document to a flowing Word document.
pub(crate) fn write_docx(doc: &crate::print::PrintDocument, fonts: &FontSet) -> crate::Result<Vec<u8>> {
    use crate::fill::PageSink;
    // A document filled as one page is paginated by Word on the report's own pages.
    let height = doc.office.paper_height.unwrap_or(doc.page_height);
    let mut sink = FlowStream::new(Vec::new(), &doc.name, doc.page_width, height, &doc.office)?;
    for page in &doc.pages {
        sink.page(page.clone(), fonts)?;
    }
    sink.finish()
}

/// The texts and pictures of a page, those in frames included.
fn collect<'a, 'b>(nodes: &'b [Node<'a>], texts: &mut Vec<&'a CellInfo>, pictures: &mut Vec<&'b Node<'a>>) {
    for node in nodes {
        match &node.what {
            What::Text(t) => {
                if !t.text.trim().is_empty() {
                    texts.push(t);
                }
            }
            What::Shape(e, children, _) => match e.shape {
                Shape::Image { data: Some(_), .. } | Shape::Picture { .. } => pictures.push(node),
                _ => collect(children, texts, pictures),
            },
        }
    }
    pictures.sort_by_key(|n| (n.y, n.x));
}

fn block_top(block: &Block<'_>) -> f32 {
    match block {
        Block::Line(l) => l.top,
        Block::Table(t) => t.rows.first().map_or(0.0, |r| r.top),
    }
}

fn jc(out: &mut String, halign: HAlign) {
    match halign {
        HAlign::Center => out.push_str("<w:jc w:val=\"center\"/>"),
        HAlign::Right => out.push_str("<w:jc w:val=\"right\"/>"),
        HAlign::Justified => out.push_str("<w:jc w:val=\"both\"/>"),
        HAlign::Left => {}
    }
}

fn indent(out: &mut String, by: f32, hanging: i32) {
    if by > INDENT_THRESHOLD || hanging > 0 {
        let _ = write!(out, "<w:ind w:left=\"{}\"", twips(by.max(0.0)));
        if hanging > 0 {
            let _ = write!(out, " w:hanging=\"{hanging}\"");
        }
        out.push_str("/>");
    }
}

/// The runs of a line of a text.
fn runs(out: &mut String, pieces: &[(&str, crate::rich::RunStyle)]) {
    for (text, style) in pieces {
        out.push_str("<w:r>");
        let complex = crate::shape::needs_shaping(text);
        run_props(out, &style.font, style.color, style.back, style.script, complex);
        let _ = write!(out, "<w:t xml:space=\"preserve\">{}</w:t></w:r>", escape(text));
    }
}

/// The styled pieces of a line of a text.
type Pieces<'a> = Vec<(&'a str, crate::rich::RunStyle)>;

/// A line of a text as an item of a list, without its bullet or number: the kind of list and
/// the level (from the indentation before the label), when it is one.
fn list_item(mut pieces: Pieces<'_>, forced: Option<ListKind>) -> (Pieces<'_>, Option<(ListKind, usize)>) {
    let Some((first, _)) = pieces.first() else { return (pieces, None) };
    let trimmed = first.trim_start_matches([' ', '\t', '\u{a0}']);
    let indent = first[..first.len() - trimmed.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
    let level = (indent / 4).min(LIST_LEVELS - 1);
    let label = label(trimmed);
    let (kind, rest) = match (label, forced) {
        (Some((kind, rest)), None) => (Some(kind), rest),
        (Some((_, rest)), Some(k)) => (Some(k), rest),
        (None, Some(k)) => (Some(k), trimmed),
        (None, None) => (None, *first),
    };
    let Some(kind) = kind else { return (pieces, None) };
    pieces[0].0 = rest;
    if pieces[0].0.is_empty() {
        pieces.remove(0);
    }
    (pieces, Some((kind, level)))
}

/// The label a line starts with (`• `, `1. `, `2) `) and the text after it.
fn label(line: &str) -> Option<(ListKind, &str)> {
    let mut chars = line.char_indices();
    let (_, c) = chars.next()?;
    if BULLETS.contains(&c) {
        let rest = &line[c.len_utf8()..];
        let text = rest.trim_start_matches([' ', '\t', '\u{a0}']);
        return (text.len() < rest.len()).then_some((ListKind::Bullet, text));
    }
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let rest = &line[digits..];
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    let text = rest.trim_start_matches([' ', '\t', '\u{a0}']);
    (text.len() < rest.len()).then_some((ListKind::Number, text))
}

/// Texts side by side on a line: one paragraph, each text after a tab stop where it starts.
fn tabbed(out: &mut String, line: &TextLine<'_>, before: f32, left: f32) {
    out.push_str("  <w:p><w:pPr>");
    let _ = write!(out, "<w:pStyle w:val=\"{NORMAL_STYLE}\"/><w:tabs>");
    for t in &line.cells[1..] {
        let (kind, at) = match t.halign {
            HAlign::Right => ("right", t.x + t.w),
            HAlign::Center => ("center", t.x + t.w / 2.0),
            _ => ("left", t.x),
        };
        let _ = write!(out, "<w:tab w:val=\"{kind}\" w:pos=\"{}\"/>", twips((at - left).max(0.0)));
    }
    out.push_str("</w:tabs>");
    if before > 0.0 {
        let _ = write!(out, "<w:spacing w:before=\"{}\"/>", twips(before));
    }
    indent(out, line.cells[0].x - left, 0);
    out.push_str("</w:pPr>");
    for (i, t) in line.cells.iter().enumerate() {
        if i > 0 {
            out.push_str("<w:r><w:tab/></w:r>");
        }
        let lines = office::styled_lines(t);
        for (n, pieces) in lines.iter().enumerate() {
            if n > 0 {
                out.push_str("<w:r><w:t xml:space=\"preserve\"> </w:t></w:r>");
            }
            runs(out, pieces);
        }
    }
    out.push_str("</w:p>\n");
}

/// A cell of a table: its width, borders, background and vertical alignment, and its text.
fn cell(out: &mut String, t: &CellInfo, width: f32) {
    let _ = write!(out, "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>", twips(width));
    let b = &t.boxed;
    let pens: [&Pen; 4] = [&b.top, &b.left, &b.bottom, &b.right];
    if pens.iter().any(|p| p.width > 0.0) {
        out.push_str("<w:tcBorders>");
        for (side, pen) in ["top", "left", "bottom", "right"].iter().zip(pens) {
            border(out, side, pen);
        }
        out.push_str("</w:tcBorders>");
    }
    if let Some(back) = t.back {
        let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(back));
    }
    let v = match t.valign {
        VAlign::Top => "top",
        VAlign::Middle => "center",
        VAlign::Bottom => "bottom",
    };
    let _ = write!(out, "<w:vAlign w:val=\"{v}\"/></w:tcPr>");
    let mut any = false;
    for pieces in office::styled_lines(t) {
        out.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\"/>");
        jc(out, t.halign);
        out.push_str("</w:pPr>");
        runs(out, &pieces);
        out.push_str("</w:p>");
        any = true;
    }
    if !any {
        out.push_str("<w:p/>");
    }
    out.push_str("</w:tc>");
}

/// A table of contents of the document's headings, which Word fills in when it opens it.
fn toc(out: &mut String) {
    let _ = writeln!(
        out,
        "  <w:p><w:r><w:fldChar w:fldCharType=\"begin\" w:dirty=\"true\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> TOC \\o \"{TOC_LEVELS}\" \\h \\z \\u </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>"
    );
}

/// The styles: body text, Word's headings, list items, the table of contents and a grid table.
fn styles() -> String {
    let mut s = String::from(STYLES_HEAD);
    // Heading sizes in half points, from level 1.
    const HEADING_SIZES: [u32; MAX_HEADING as usize] = [32, 28, 26, 24, 22, 22];
    for level in 1..=MAX_HEADING {
        let size = HEADING_SIZES[level as usize - 1];
        let _ = writeln!(
            s,
            "<w:style w:type=\"paragraph\" w:styleId=\"{HEADING_STYLE}{level}\"><w:name w:val=\"heading {level}\"/><w:basedOn w:val=\"{NORMAL_STYLE}\"/><w:next w:val=\"{NORMAL_STYLE}\"/><w:uiPriority w:val=\"9\"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"240\" w:after=\"120\"/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{size}\"/></w:rPr></w:style>",
            level - 1
        );
    }
    for level in 1..=3 {
        let _ = writeln!(
            s,
            "<w:style w:type=\"paragraph\" w:styleId=\"TOC{level}\"><w:name w:val=\"toc {level}\"/><w:basedOn w:val=\"{NORMAL_STYLE}\"/><w:next w:val=\"{NORMAL_STYLE}\"/><w:uiPriority w:val=\"39\"/><w:unhideWhenUsed/><w:pPr><w:spacing w:after=\"100\"/><w:ind w:left=\"{}\"/></w:pPr></w:style>",
            (level - 1) * 220
        );
    }
    s.push_str(STYLES_TAIL);
    s
}

/// Bulleted and numbered lists, and one instance of them per list of the document.
fn numbering(lists: &[ListKind]) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\n",
    );
    const BULLET_TEXTS: [&str; LIST_LEVELS] = ["\u{2022}", "\u{25E6}", "\u{25AA}"];
    const NUMBER_FORMATS: [&str; LIST_LEVELS] = ["decimal", "lowerLetter", "lowerRoman"];
    for (id, bullet) in [(BULLET_ABSTRACT, true), (NUMBER_ABSTRACT, false)] {
        let _ = write!(s, "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>");
        for level in 0..LIST_LEVELS {
            let (format, text) = if bullet {
                ("bullet", BULLET_TEXTS[level].to_string())
            } else {
                (NUMBER_FORMATS[level], format!("%{}.", level + 1))
            };
            let left = LIST_INDENT * (level as i32 + 1);
            let _ = write!(
                s,
                "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"{LIST_HANGING}\"/></w:pPr></w:lvl>"
            );
        }
        s.push_str("</w:abstractNum>\n");
    }
    for (i, kind) in lists.iter().enumerate() {
        let abstract_id = match kind {
            ListKind::Bullet => BULLET_ABSTRACT,
            ListKind::Number => NUMBER_ABSTRACT,
        };
        let id = i + FIRST_LIST;
        let _ = write!(s, "<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{abstract_id}\"/>");
        if *kind == ListKind::Number {
            // Each list counts from 1.
            s.push_str("<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride>");
        }
        s.push_str("</w:num>\n");
    }
    s.push_str("</w:numbering>\n");
    s
}

const STYLES_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\n<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"DejaVu Sans\" w:hAnsi=\"DejaVu Sans\" w:eastAsia=\"DejaVu Sans\" w:cs=\"DejaVu Sans\"/><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"80\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\n<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\n<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\"><w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>\n";

const STYLES_TAIL: &str = "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:uiPriority w:val=\"34\"/><w:qFormat/><w:pPr><w:ind w:left=\"720\"/><w:contextualSpacing/></w:pPr></w:style>\n<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>\n<w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/><w:basedOn w:val=\"TableNormal\"/><w:uiPriority w:val=\"39\"/><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/></w:tblBorders></w:tblPr></w:style>\n</w:styles>\n";

const SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"720\"/><w:characterSpacingControl w:val=\"doNotCompress\"/>{update}<w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>\n";

/// Asks Word to update the fields (the table of contents) when it opens the document.
const UPDATE_FIELDS: &str = "<w:updateFields w:val=\"true\"/>";

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_start_list_items() {
        assert_eq!(label("\u{2022} Café"), Some((ListKind::Bullet, "Café")));
        assert_eq!(label("12. Año nuevo"), Some((ListKind::Number, "Año nuevo")));
        assert_eq!(label("3) Ñame"), Some((ListKind::Number, "Ñame")));
        assert_eq!(label("2026 fue un buen año"), None);
        assert_eq!(label("-5 grados"), None);
        assert_eq!(label("Texto"), None);
    }
}
