//! Excel (XLSX) export, following JasperReports' `JRXlsxExporter` with its defaults: all pages
//! on one sheet named after the report (or one sheet per book part), the page cut into cells at element edges
//! (page margins kept), each text in the cells it covers (merged), with its font, colors,
//! borders and alignment. Values are written as text, like Jasper's default; numbers can be
//! written as numbers instead.

use crate::fonts::FontSet;
use crate::grid::{self, Cell, CellStyle, Nature, Sides, What};
use crate::image::{ImageData, Pixels};
use crate::model::{BoxStyle, Color, HAlign, LineStyle, Pen, Rotation, ScaleImage, VAlign};
use crate::print::{CellInfo, ElementInfo, PrintDocument, PrintItem, PrintPage, Shape};
use crate::rich::Script;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// Options for [`write_xlsx`].
#[derive(Debug, Clone, Default)]
pub struct XlsxOptions {
    /// Write numeric values as numbers with their format pattern, instead of the formatted
    /// text (JasperReports' `net.sf.jasperreports.export.xls.detect.cell.type`). In ODS, dates
    /// and times are also written as dates and times, when their pattern is all digits.
    pub detect_cell_type: bool,
}

pub(crate) const NATURE: Nature = Nature { span: true, texts_only: false };

/// Most rows and columns a sheet holds.
pub(crate) const MAX_ROWS: usize = 1_048_576;
pub(crate) const MAX_COLUMNS: usize = 16_384;

fn io(e: std::io::Error) -> crate::Error {
    crate::Error::Io(e.to_string())
}

/// The columns of a workbook: the edges of the elements of every page. They have to be known
/// before the first row is written, which is why a workbook is made in two passes: every
/// page goes through here first, then through [`XlsxStream`].
#[derive(Debug, Clone)]
pub struct XlsxColumns {
    pub(crate) cuts: grid::Cuts,
    /// How wide the texts between two edges (left, right) are, in Excel's character widths,
    /// and whether they ask to fit their column ([`crate::office::XLS_AUTO_FIT_COLUMN`]).
    fits: HashMap<(i32, i32), Fit>,
}

/// The widest text between two edges of the columns.
#[derive(Debug, Clone, Copy, Default)]
struct Fit {
    width: f32,
    /// Some text there asks for its column to fit it, or not to.
    asked: Option<bool>,
}

impl Default for XlsxColumns {
    fn default() -> XlsxColumns {
        XlsxColumns { cuts: grid::Cuts::columns(), fits: HashMap::new() }
    }
}

/// Excel's width (in characters of its default font, 11 points) of a text of this font.
fn text_width(t: &CellInfo) -> f32 {
    const DEFAULT_SIZE: f32 = 11.0;
    const BOLD_FACTOR: f32 = 1.1;
    const PADDING: f32 = 2.0;
    let chars = t.text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    let bold = if t.font.bold { BOLD_FACTOR } else { 1.0 };
    chars * t.font.size / DEFAULT_SIZE * bold + PADDING
}

/// The widest Excel column.
const MAX_COLUMN_WIDTH: f32 = 255.0;

fn measure(nodes: &[grid::Node<'_>], fits: &mut HashMap<(i32, i32), Fit>) {
    for n in nodes {
        match &n.what {
            What::Text(t) => {
                let fit = fits.entry((n.x, n.x + n.w)).or_default();
                fit.width = fit.width.max(text_width(t));
                if let Some(asked) = t.hints.as_ref().and_then(|h| h.auto_fit) {
                    fit.asked = Some(asked || fit.asked == Some(true));
                }
            }
            What::Shape(_, children, _) => measure(children, fits),
        }
    }
}

impl XlsxColumns {
    pub fn new() -> XlsxColumns {
        XlsxColumns::default()
    }

    /// Takes the edges of one page.
    pub fn add(&mut self, items: &[PrintItem]) {
        let nodes = grid::nodes(items);
        grid::add_x_cuts(&nodes, NATURE, &mut self.cuts);
        measure(&nodes, &mut self.fits);
    }
}

impl crate::fill::PageSink for XlsxColumns {
    fn page(&mut self, page: crate::print::PrintPage, _fonts: &FontSet) -> crate::Result<()> {
        self.add(&page.items);
        Ok(())
    }
}

/// The first of the two passes of a workbook: finds its columns, and keeps the pages while
/// the report is small enough to be written from them without a second pass.
pub(crate) struct FirstPass {
    columns: XlsxColumns,
    kept: Option<Vec<crate::print::PrintPage>>,
    items: usize,
}

/// Most elements kept from the first pass (about 100 MB of pages).
pub(crate) const KEEP_ITEMS: usize = 100_000;

impl FirstPass {
    pub fn new() -> FirstPass {
        FirstPass { columns: XlsxColumns::new(), kept: Some(Vec::new()), items: 0 }
    }

    /// The columns, and the pages if they were all kept.
    pub fn done(self) -> (XlsxColumns, Option<Vec<crate::print::PrintPage>>) {
        (self.columns, self.kept)
    }
}

impl crate::fill::PageSink for FirstPass {
    fn page(&mut self, page: crate::print::PrintPage, _fonts: &FontSet) -> crate::Result<()> {
        self.columns.add(&page.items);
        self.items += page.items.len();
        if self.items > KEEP_ITEMS {
            self.kept = None;
        } else if let Some(kept) = &mut self.kept {
            kept.push(page);
        }
        Ok(())
    }
}

/// Writes a workbook to `out` page by page: each page's rows are compressed and sent on as
/// they are made, so the sheet is never in memory. What is kept until the end is small: the
/// styles, the merged ranges and the pictures.
pub struct XlsxStream<W: std::io::Write> {
    zip: crate::zip::ZipStream<W>,
    index: usize,
    xcuts: grid::Cuts,
    names: Vec<String>,
    height: i32,
    options: XlsxOptions,
    styles: Styles,
    pictures: Pictures,
    merges: String,
    rows: String,
    row_no: usize,
    pages_done: usize,
    name: String,
    tail: String,
    /// `<hyperlink>` entries, the external targets they name (by relationship number) and
    /// the anchors (defined names), as JasperReports' exporter writes them.
    hyperlinks: String,
    targets: Vec<String>,
    anchors: Vec<(String, String)>,
    /// The start of the sheet, written with the first page: its frozen panes come from it.
    head: Option<SheetHead>,
    office: crate::office::OfficeSettings,
    /// The texts' widths, for columns that fit them.
    fits: HashMap<(i32, i32), Fit>,
    /// The cells the autofilter starts and ends at (row from 1, column from 0).
    filter_start: Option<(usize, usize)>,
    filter_end: Option<(usize, usize)>,
    /// The sheet has formulas: Excel calculates them when it opens the workbook.
    formulas: bool,
}

/// What a sheet starts with, before its rows.
struct SheetHead {
    landscape: bool,
    width: i32,
}

/// An anchor as an Excel name: only the letters, digits and underscores of it (Java's `\\W`
/// removed, as JasperReports does).
pub(crate) fn excel_name(anchor: &str) -> String {
    anchor.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect()
}

/// The links and anchors among `items`, in order.
pub(crate) fn links(items: &[PrintItem], out: &mut Vec<std::sync::Arc<crate::print::LinkInfo>>) {
    for item in items {
        match item {
            PrintItem::Link(l)
                if !crate::print::is_page_size(l)
                    && !crate::chart::native::is_marker(l)
                    && (l.target.is_some() || l.anchor.is_some()) =>
            {
                out.push(l.clone())
            }
            PrintItem::Group(inner) | PrintItem::Paragraphs(_, inner) => links(inner, out),
            _ => {}
        }
    }
}

impl<W: std::io::Write> XlsxStream<W> {
    /// `columns` must have seen every page that will be written. `name` is the report's,
    /// for the sheet.
    pub fn new(
        out: W,
        columns: XlsxColumns,
        name: &str,
        page_width: f32,
        page_height: f32,
        landscape: bool,
        options: XlsxOptions,
    ) -> crate::Result<XlsxStream<W>> {
        Self::start(workbook_zip(out)?, columns, name, (page_width, page_height, landscape), options, Styles::new(), 1)
    }

    fn start(
        mut zip: crate::zip::ZipStream<W>,
        columns: XlsxColumns,
        name: &str,
        (page_width, page_height, landscape): (f32, f32, bool),
        options: XlsxOptions,
        styles: Styles,
        index: usize,
    ) -> crate::Result<Self> {
        let width = page_width.round() as i32;
        let height = page_height.round() as i32;
        let mut xcuts = columns.cuts;
        xcuts.close(width);
        if xcuts.spans() > MAX_COLUMNS {
            return Err(crate::Error::Limit(format!(
                "the report needs {} columns and a sheet holds {MAX_COLUMNS}",
                xcuts.spans()
            )));
        }
        zip.begin(&format!("xl/worksheets/sheet{index}.xml")).map_err(io)?;
        Ok(XlsxStream {
            zip,
            index,
            names: (0..xcuts.spans()).map(column_name).collect(),
            xcuts,
            height,
            options,
            styles,
            pictures: Pictures { anchors: String::new(), media: Vec::new(), names: HashMap::new(), charts: Vec::new() },
            merges: String::new(),
            rows: String::new(),
            row_no: 0,
            pages_done: 0,
            name: sheet_name(name),
            tail: String::new(),
            hyperlinks: String::new(),
            targets: Vec::new(),
            anchors: Vec::new(),
            head: Some(SheetHead { landscape, width }),
            office: crate::office::OfficeSettings::default(),
            fits: columns.fits,
            filter_start: None,
            filter_end: None,
            formulas: false,
        })
    }

    /// What the template asks of Excel (see [`crate::office`]): numbers as numbers, frozen
    /// rows and columns, columns as wide as their texts, the currency of number formats.
    pub fn office(mut self, office: &crate::office::OfficeSettings) -> Self {
        self.options.detect_cell_type |= office.xls_detect_cell_type;
        self.styles.currency = office.currency_symbol.clone();
        self.office = office.clone();
        self
    }

    /// Writes the start of the sheet: its view (with the panes frozen at `freeze`, the first
    /// row and column that scroll, from 0), its columns and its page setup.
    fn write_head(&mut self, freeze: (usize, usize)) -> crate::Result<()> {
        let Some(head) = self.head.take() else { return Ok(()) };
        let mut sheet = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<worksheet\n xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"\n xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\n<sheetPr>\n<outlinePr summaryBelow=\"0\"/>\n</sheetPr><dimension ref=\"A1\"/><sheetViews><sheetView workbookViewId=\"0\"",
        );
        let (row, col) = freeze;
        if row > 0 || col > 0 {
            let pane = match (row > 0, col > 0) {
                (true, true) => "bottomRight",
                (true, false) => "bottomLeft",
                _ => "topRight",
            };
            sheet.push('>');
            sheet.push_str("<pane");
            if col > 0 {
                let _ = write!(sheet, " xSplit=\"{col}\"");
            }
            if row > 0 {
                let _ = write!(sheet, " ySplit=\"{row}\"");
            }
            let _ = write!(
                sheet,
                " topLeftCell=\"{}{}\" activePane=\"{pane}\" state=\"frozen\"/><selection pane=\"{pane}\"/></sheetView>",
                column_name(col),
                row + 1
            );
        } else {
            sheet.push_str("/>");
        }
        sheet.push_str("</sheetViews>\n<sheetFormatPr defaultRowHeight=\"15\"/>\n<cols>\n");
        let widths = self.column_widths();
        for (i, w) in widths.iter().enumerate() {
            let _ = writeln!(sheet, "<col min=\"{0}\" max=\"{0}\" customWidth=\"1\" width=\"{1}\"/>", i + 1, java_float(*w));
        }
        sheet.push_str("</cols>\n<sheetData>\n");
        let orientation = if head.landscape { "landscape" } else { "portrait" };
        let mut tail =
            String::from("<pageMargins left=\"0.0\" right=\"0.0\" top=\"0.0\" bottom=\"0.00\" header=\"0.0\" footer=\"0.0\"/>\n");
        match paper_size(head.width, self.height) {
            Some(n) => {
                let _ = writeln!(tail, "<pageSetup orientation=\"{orientation}\" paperSize=\"{n}\"/>");
            }
            None => {
                let _ = writeln!(tail, "<pageSetup orientation=\"{orientation}\"/>");
            }
        }
        tail.push_str("<drawing r:id=\"rIdDr1\"/></worksheet>");
        self.tail = tail;
        self.zip.write(sheet.as_bytes()).map_err(io)
    }

    /// The widths of the columns: those of the report's layout, or, for a column that fits
    /// its texts, the width of the widest text that is in it alone.
    fn column_widths(&self) -> Vec<f32> {
        let mut widths: Vec<f32> = (0..self.xcuts.spans()).map(|i| self.xcuts.size(i) as f32 / 6.0).collect();
        let mut fitted: Vec<Option<f32>> = vec![None; widths.len()];
        for (&(left, right), fit) in &self.fits {
            if !fit.asked.unwrap_or(self.office.xls_auto_fit_column) {
                continue;
            }
            let (first, last) = (self.xcuts.index(left), self.xcuts.index(right));
            if last == first + 1 && first < widths.len() {
                let w = fit.width.min(MAX_COLUMN_WIDTH);
                fitted[first] = Some(fitted[first].map_or(w, |f: f32| f.max(w)));
            }
        }
        for (w, f) in widths.iter_mut().zip(fitted) {
            if let Some(f) = f {
                *w = f;
            }
        }
        widths
    }

    /// Writes the rows of one page.
    pub fn add(&mut self, items: &[PrintItem], fonts: &FontSet) -> crate::Result<()> {
        self.add_page(items, fonts, None)
    }

    /// The first row and column that scroll (from 0): the report's properties, else the edges
    /// of the first elements of the first page that ask for them.
    fn freeze(&self, g: &grid::PageGrid<'_>, first: usize) -> (usize, usize) {
        use crate::office::{ColumnEdge, RowEdge};
        let mut row = self.office.xls_freeze_row.map(|r| r as usize - 1);
        let mut col = self.office.xls_freeze_column.map(|c| c as usize);
        for (ri, cells) in g.cells.iter().enumerate() {
            for (ci, cell) in cells.iter().enumerate() {
                let Cell::Element { node, rows: rs, cols: cs, .. } = cell else { continue };
                let What::Text(t) = &node.what else { continue };
                let Some(h) = &t.hints else { continue };
                if row.is_none() {
                    row = h.freeze_row.map(|e| first + ri + if e == RowEdge::Bottom { *rs } else { 0 });
                }
                if col.is_none() {
                    col = h.freeze_column.map(|e| ci + if e == ColumnEdge::Right { *cs } else { 0 });
                }
            }
        }
        (row.unwrap_or(0), col.unwrap_or(0))
    }

    /// Where the autofilter starts and ends, and whether the page has formulas.
    fn office_cells(&mut self, g: &grid::PageGrid<'_>, first: usize) {
        use crate::office::FilterEdge;
        for (ri, cells) in g.cells.iter().enumerate() {
            for (ci, cell) in cells.iter().enumerate() {
                let Cell::Element { node, cols: cs, .. } = cell else { continue };
                let What::Text(t) = &node.what else { continue };
                let Some(h) = &t.hints else { continue };
                self.formulas |= h.formula.is_some();
                let at = (first + ri + 1, ci);
                match h.auto_filter {
                    Some(FilterEdge::Start) => {
                        self.filter_start.get_or_insert(at);
                    }
                    Some(FilterEdge::End) => self.filter_end = Some((at.0, ci + cs - 1)),
                    Some(FilterEdge::Both) => {
                        self.filter_start.get_or_insert(at);
                        self.filter_end = Some((at.0, ci + cs - 1));
                    }
                    None => {}
                }
            }
        }
    }

    /// The range of the autofilter: from its start to its end column, down to the last row.
    fn filter_range(&self) -> Option<String> {
        let (row, col) = self.filter_start?;
        let end_col = self.filter_end.map_or(col, |(_, c)| c).max(col);
        let last = self.row_no.max(row);
        Some(format!("{}{row}:{}{last}", column_name(col), column_name(end_col)))
    }

    fn add_page(&mut self, items: &[PrintItem], fonts: &FontSet, book_links: Option<&BookPageLinks>) -> crate::Result<()> {
        let nodes = grid::nodes(items);
        let g = grid::layout(&nodes, &mut self.xcuts, self.height, NATURE);
        if self.row_no + g.cells.len() > MAX_ROWS {
            return Err(crate::Error::Limit(format!(
                "the report has more rows than a sheet holds ({MAX_ROWS}): page {} would go past the last one. \
                 Export it as CSV, or in parts",
                self.pages_done + 1
            )));
        }
        if self.head.is_some() {
            let freeze = self.freeze(&g, self.row_no);
            self.write_head(freeze)?;
        }
        self.office_cells(&g, self.row_no);
        let (styles, pictures, merges, rows, names, options) =
            (&mut self.styles, &mut self.pictures, &mut self.merges, &mut self.rows, &self.names, &self.options);
        rows.clear();
        let first = self.row_no;
        let mut row_no = self.row_no;
        for (ri, cells) in g.cells.iter().enumerate() {
            row_no += 1;
            let _ = writeln!(rows, "<row r=\"{row_no}\" customHeight=\"1\" ht=\"{}\">", g.rows.size(ri));
            let mut xfs = vec![0usize; cells.len()];
            let row_text = row_no.to_string();
            for (ci, cell) in cells.iter().enumerate() {
                let (xf, content) = match cell {
                    Cell::Empty(style) => (styles.shape_xf(style, style.boxed), String::new()),
                    Cell::Element { node, rows: rs, cols: cs, style } => {
                        if let What::Shape(e, _, drawn) = &node.what {
                            pictures.add(fonts, e, drawn, node.w, node.h, ci, first + ri, *cs, *rs, self.pages_done);
                        }
                        if *rs > 1 || *cs > 1 {
                            let _ = writeln!(
                                merges,
                                "<mergeCell ref=\"{}{row_text}:{}{}\"/>",
                                names[ci],
                                names[ci + cs - 1],
                                first + ri + rs
                            );
                        }
                        styles.element(node, style, options)
                    }
                    Cell::Occupied(r0, c0) => {
                        // Written with the style of the element covering it (set earlier in
                        // this row, or in a row above).
                        let xf = if *r0 == ri { xfs[*c0] } else { g.anchor_xf(*r0, *c0, styles, options) };
                        (xf, String::new())
                    }
                };
                xfs[ci] = xf;
                rows.push_str("  <c r=\"");
                rows.push_str(&names[ci]);
                rows.push_str(&row_text);
                rows.push_str("\" s=\"");
                rows.push_str(&itoa(xf));
                rows.push_str(if content.starts_with("<v>") || content.starts_with("<f>") {
                    "\">"
                } else {
                    "\" t=\"inlineStr\">"
                });
                rows.push_str(&content);
                rows.push_str("</c>");
            }
            rows.push_str("</row>\n");
        }
        // Links on the cell where their element starts; anchors as names of that cell.
        let mut found = Vec::new();
        links(items, &mut found);
        for link in found {
            let col = self.xcuts.index(link.x.round() as i32).min(self.names.len().saturating_sub(1));
            let row = first + g.rows.index(link.y.round() as i32) + 1;
            let Some(column) = self.names.get(col) else { continue };
            if let Some(anchor) = &link.anchor {
                let name = excel_name(anchor);
                if !name.is_empty() && !self.anchors.iter().any(|(n, _)| *n == name) {
                    self.anchors.push((name, format!("${column}${row}")));
                }
            }
            use crate::print::LinkTarget;
            let external = |t: &mut Vec<String>, target: String| -> usize {
                match t.iter().position(|x| *x == target) {
                    Some(i) => i,
                    None => {
                        t.push(target);
                        t.len() - 1
                    }
                }
            };
            let at = format!("{column}{row}");
            match &link.target {
                Some(LinkTarget::Url(url)) => {
                    let i = external(&mut self.targets, url.clone());
                    let _ = writeln!(self.hyperlinks, "<hyperlink ref=\"{at}\" r:id=\"rIdLnk{i}\"/>");
                }
                Some(LinkTarget::RemoteAnchor { file, anchor }) => {
                    let i = external(&mut self.targets, format!("{file}#{anchor}"));
                    let _ = writeln!(self.hyperlinks, "<hyperlink ref=\"{at}\" r:id=\"rIdLnk{i}\"/>");
                }
                Some(LinkTarget::RemotePage { file, page }) => {
                    let i = external(&mut self.targets, format!("{file}#JR_PAGE_ANCHOR_0_{page}"));
                    let _ = writeln!(self.hyperlinks, "<hyperlink ref=\"{at}\" r:id=\"rIdLnk{i}\"/>");
                }
                Some(LinkTarget::Anchor(a)) => {
                    let _ = writeln!(self.hyperlinks, "<hyperlink ref=\"{at}\" location=\"{}\"/>", escape(&excel_name(a)));
                }
                Some(LinkTarget::Page(p)) => {
                    let location = match book_links {
                        Some(links) => links.get(p).map(BookPageLocation::xlsx),
                        None => Some(format!("JR_PAGE_ANCHOR_0_{p}")),
                    };
                    if let Some(location) = location {
                        let _ = writeln!(self.hyperlinks, "<hyperlink ref=\"{at}\" location=\"{}\"/>", escape(&location));
                    }
                }
                None => {}
            }
        }
        drop(g);
        self.row_no = row_no;
        self.pages_done += 1;
        self.zip.write(self.rows.as_bytes()).map_err(io)
    }

    /// Ends the sheet and writes the rest of the workbook.
    pub fn finish(mut self) -> crate::Result<W> {
        self.close_sheet()?;
        if self.pages_done > 0 {
            self.anchors.insert(0, (page_anchor(0), "$A$1".into()));
        }
        let sheet = Worksheet {
            name: std::mem::take(&mut self.name),
            anchors: std::mem::take(&mut self.anchors),
            filter: self.filter_range(),
            formulas: self.formulas,
            charts: self.chart_paths(),
        };
        write_workbook(&mut self.zip, &self.styles, &[sheet])?;
        self.write_sheet_parts()?;
        self.zip.finish().map_err(io)
    }

    fn finish_sheet(mut self) -> crate::Result<(crate::zip::ZipStream<W>, Styles, Worksheet)> {
        self.close_sheet()?;
        self.write_sheet_parts()?;
        let filter = self.filter_range();
        let charts = self.chart_paths();
        Ok((self.zip, self.styles, Worksheet { name: self.name, anchors: self.anchors, filter, formulas: self.formulas, charts }))
    }

    fn close_sheet(&mut self) -> crate::Result<()> {
        if self.head.is_some() {
            let freeze = (
                self.office.xls_freeze_row.map_or(0, |r| r as usize - 1),
                self.office.xls_freeze_column.map_or(0, |c| c as usize),
            );
            self.write_head(freeze)?;
        }
        let mut end = String::new();
        if self.pages_done == 0 {
            // A report without pages: JasperReports still writes one empty row the height of a
            // page, and no anchor for it.
            let xf = self.styles.xf(0, Color::WHITE, 0, 0, "wrapText=\"true\"", false);
            let _ = writeln!(
                end,
                "<row r=\"1\" customHeight=\"1\" ht=\"{}\">\n<c r=\"A1\" s=\"{xf}\" t=\"inlineStr\"/>\n</row>",
                self.height
            );
        }
        end.push_str("</sheetData>\n");
        if let Some(range) = self.filter_range() {
            let _ = writeln!(end, "<autoFilter ref=\"{range}\"/>");
        }
        if !self.merges.is_empty() {
            end.push_str("<mergeCells>\n");
            end.push_str(&self.merges);
            end.push_str("</mergeCells>\n");
        }
        if !self.hyperlinks.is_empty() {
            end.push_str("<hyperlinks>\n");
            end.push_str(&self.hyperlinks);
            end.push_str("</hyperlinks>\n");
        }
        end.push_str(&self.tail);
        let zip = &mut self.zip;
        zip.write(end.as_bytes()).map_err(io)?;
        zip.end().map_err(io)?;
        Ok(())
    }

    /// The parts of the sheet's charts.
    fn chart_paths(&self) -> Vec<String> {
        (1..=self.pictures.charts.len()).map(|k| crate::ooxml::chart::chart_path("xl", format!("{}_{k}", self.index))).collect()
    }

    fn write_sheet_parts(&mut self) -> crate::Result<()> {
        let zip = &mut self.zip;
        let index = self.index;
        let media_prefix = if index == 1 { String::new() } else { format!("sheet{index}_") };
        let mut rels = SHEET_RELS.replace("drawing1.xml", &format!("drawing{index}.xml"));
        rels.truncate(rels.len() - "</Relationships>\n".len());
        for (i, target) in self.targets.iter().enumerate() {
            let _ = writeln!(
                rels,
                " <Relationship Id=\"rIdLnk{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                escape(target)
            );
        }
        rels.push_str("</Relationships>\n");
        zip.add(&format!("xl/worksheets/_rels/sheet{index}.xml.rels"), rels.as_bytes()).map_err(io)?;
        zip.add(&format!("xl/drawings/drawing{index}.xml"), self.pictures.drawing().as_bytes()).map_err(io)?;
        zip.add(&format!("xl/drawings/_rels/drawing{index}.xml.rels"), self.pictures.rels(&media_prefix, index).as_bytes())
            .map_err(io)?;
        for (k, chart) in self.pictures.charts.iter().enumerate() {
            crate::ooxml::chart::write_literal(zip, "xl", format!("{index}_{}", k + 1), chart)?;
        }
        for (name, bytes) in &self.pictures.media {
            zip.add(&format!("xl/media/{media_prefix}{name}"), bytes).map_err(io)?;
        }
        Ok(())
    }
}

impl<W: std::io::Write> crate::fill::PageSink for XlsxStream<W> {
    fn page(&mut self, page: crate::print::PrintPage, fonts: &FontSet) -> crate::Result<()> {
        self.add(&page.items, fonts)
    }
}

/// Worksheets and drawings use matching indexes in the workbook package.
fn workbook_zip<W: std::io::Write>(out: W) -> crate::Result<crate::zip::ZipStream<W>> {
    let mut zip = crate::zip::ZipStream::new(out);
    zip.add("_rels/.rels", ROOT_RELS.as_bytes()).map_err(io)?;
    Ok(zip)
}

struct Worksheet {
    name: String,
    anchors: Vec<(String, String)>,
    /// The range of the sheet's autofilter.
    filter: Option<String>,
    formulas: bool,
    /// The parts of the charts of the sheet.
    charts: Vec<String>,
}

fn write_workbook<W: std::io::Write>(
    zip: &mut crate::zip::ZipStream<W>,
    styles: &Styles,
    sheets: &[Worksheet],
) -> crate::Result<()> {
    let mut tabs = String::new();
    let mut defined_names = String::new();
    let mut names = HashSet::new();
    let mut rels = WORKBOOK_RELS.trim_end_matches("</Relationships>\n").to_owned();
    for (i, sheet) in sheets.iter().enumerate() {
        let index = i + 1;
        let _ = writeln!(tabs, "  <sheet name=\"{}\" sheetId=\"{index}\" r:id=\"rId{index}\"/>", escape(&sheet.name));
        if index > 1 {
            let _ = writeln!(rels, " <Relationship Id=\"rId{index}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{index}.xml\"/>");
        }
        let quoted = escape(&sheet.name.replace('\'', "''"));
        if let Some(range) = &sheet.filter {
            // Excel's name for the range of a sheet's autofilter.
            let absolute = range.split(':').map(absolute_cell).collect::<Vec<_>>().join(":");
            let _ = writeln!(
                defined_names,
                "<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"{i}\" hidden=\"1\">'{quoted}'!{absolute}</definedName>"
            );
        }
        for (name, cell) in &sheet.anchors {
            // A workbook-global name points to the first occurrence in document order.
            if sheets.len() == 1 || names.insert(name.to_ascii_lowercase()) {
                let _ = writeln!(defined_names, "<definedName name=\"{name}\">'{quoted}'!{cell}</definedName>");
            }
        }
    }
    rels.push_str("</Relationships>\n");
    if !defined_names.is_empty() {
        defined_names = format!("<definedNames>\n{defined_names}</definedNames>\n");
    }
    if sheets.iter().any(|s| s.formulas) {
        // Formulas are written without their values: Excel works them out when it opens the file.
        defined_names.push_str("<calcPr fullCalcOnLoad=\"1\"/>\n");
    }
    zip.add(
        "docProps/app.xml",
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">\n  <Application>ferroreport {}</Application>\n</Properties>\n",
            env!("CARGO_PKG_VERSION")
        )
        .as_bytes(),
    )
    .map_err(io)?;
    zip.add("docProps/core.xml", CORE.as_bytes()).map_err(io)?;
    zip.add(
        "xl/workbook.xml",
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<workbook\n xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"\n xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\n<workbookPr filterPrivacy=\"1\" codeName=\"ThisWorkbook\"/>\n<sheets>\n{tabs}</sheets>\n{defined_names}</workbook>\n"
        )
        .as_bytes(),
    )
    .map_err(io)?;
    zip.add("xl/_rels/workbook.xml.rels", rels.as_bytes()).map_err(io)?;
    // The content types come last: the charts of every sheet are known by now.
    let mut types = CONTENT_TYPES.trim_end_matches("</Types>\n").to_owned();
    for index in 2..=sheets.len() {
        let _ = writeln!(types, "  <Override PartName=\"/xl/worksheets/sheet{index}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>");
        let _ = writeln!(types, "  <Override PartName=\"/xl/drawings/drawing{index}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/>");
    }
    types.push_str(&crate::ooxml::chart::content_types(sheets.iter().flat_map(|s| s.charts.iter().map(String::as_str))));
    types.push_str("</Types>\n");
    zip.add("[Content_Types].xml", types.as_bytes()).map_err(io)?;
    zip.add("xl/styles.xml", styles.xml().as_bytes()).map_err(io)
}

/// A part starts at its named first page and continues up to the next part.
pub(crate) struct SheetPart<'a> {
    pub name: String,
    pub pages: &'a [PrintPage],
    pub offset: usize,
    marked: bool,
    pub format: (f32, f32, bool),
}

impl SheetPart<'_> {
    pub(crate) fn columns(&self) -> XlsxColumns {
        let mut columns = XlsxColumns::new();
        for page in self.pages {
            columns.add(&page.items);
        }
        columns
    }
}

pub(crate) fn book_sheets(doc: &PrintDocument) -> Vec<SheetPart<'_>> {
    let mut starts: Vec<_> = doc.pages.iter().enumerate().filter_map(|(i, page)| Some((i, page.part_name()?))).collect();
    if starts.first().is_some_and(|&(offset, _)| offset > 0) {
        // A caller can prepend pages or slice a filled document in the middle of a part.
        starts.insert(0, (0, doc.name.as_str()));
    }
    let mut used = HashSet::new();
    starts
        .iter()
        .enumerate()
        .map(|(index, &(offset, name))| {
            let last = starts.get(index + 1).map_or(doc.pages.len(), |(i, _)| *i);
            let pages = &doc.pages[offset..last];
            let first = &pages[0];
            let size = first.size();
            let (w, h) = size.unwrap_or((doc.page_width, doc.page_height));
            let landscape = first.landscape().unwrap_or_else(|| size.map_or(doc.landscape, |(w, h)| w > h));
            SheetPart {
                name: unique_book_sheet_name(name, &mut used),
                pages,
                offset,
                marked: first.part_name().is_some(),
                format: (w, h, landscape),
            }
        })
        .collect()
}

pub(crate) fn page_anchor(part: usize) -> String {
    format!("JR_PAGE_ANCHOR_{part}_1")
}

/// LocalPage numbers are document-wide. A first page has a named anchor; other pages use
/// their cell address so they remain linkable without adding names JasperReports omits.
pub(crate) enum BookPageLocation {
    Anchor(usize),
    Cell { sheet: String, row: usize },
}

impl BookPageLocation {
    fn xlsx(&self) -> String {
        match self {
            Self::Anchor(part) => page_anchor(*part),
            Self::Cell { sheet, row } => format!("'{}'!$A${row}", sheet.replace('\'', "''")),
        }
    }

    pub(crate) fn ods(&self) -> String {
        match self {
            Self::Anchor(part) => format!("#{}", page_anchor(*part)),
            Self::Cell { sheet, row } => format!("#'{}'.A{row}", sheet.replace('\'', "''")),
        }
    }
}

pub(crate) type BookPageLinks = HashMap<u32, BookPageLocation>;

pub(crate) fn book_page_links(parts: &[SheetPart<'_>]) -> BookPageLinks {
    let mut targets = HashSet::new();
    let mut found = Vec::new();
    for part in parts {
        for page in part.pages {
            found.clear();
            links(&page.items, &mut found);
            targets.extend(found.iter().filter_map(|link| match link.target {
                Some(crate::print::LinkTarget::Page(page)) => Some(page as usize),
                _ => None,
            }));
        }
    }
    let mut locations = HashMap::new();
    for (index, part) in parts.iter().enumerate() {
        let Some(last) = (part.offset + 1..=part.offset + part.pages.len()).rev().find(|n| targets.contains(n)) else {
            continue;
        };
        let mut row = 1;
        for (i, page) in part.pages.iter().enumerate().take(last - part.offset) {
            let number = part.offset + i + 1;
            if targets.contains(&number) {
                let location = if i == 0 {
                    BookPageLocation::Anchor(index)
                } else {
                    BookPageLocation::Cell { sheet: part.name.clone(), row }
                };
                locations.insert(number as u32, location);
            }
            if number < last {
                row += grid::row_cuts(&grid::nodes(&page.items), part.format.1.round() as i32, NATURE).spans();
            }
        }
    }
    locations
}

fn unique_book_sheet_name(name: &str, used: &mut HashSet<String>) -> String {
    // Normalize before comparing names. XML folds literal line breaks and tabs
    // in an attribute to spaces, and cannot represent most control characters.
    let normalized: String = name
        .replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\r' => Some(' '),
            '[' | ']' | ':' | '*' | '?' | '/' | '\\' => Some('_'),
            '\u{fffe}' | '\u{ffff}' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let stem = normalized.trim_matches(|c: char| c.is_whitespace() || c == '\'');
    let base = clip_book_sheet_name(stem, 31);
    let base = if base.is_empty() { "Sheet1" } else { base };
    let mut name = base.to_owned();
    for n in 2.. {
        if used.insert(name.to_lowercase()) {
            break;
        }
        let suffix = format!(" ({n})");
        let stem = clip_book_sheet_name(base, 31 - suffix.len());
        name = format!("{stem}{suffix}");
    }
    name
}

/// Clip at a UTF-16 boundary and trim apostrophes exposed by clipping.
fn clip_book_sheet_name(name: &str, max_units: usize) -> &str {
    let mut units = 0;
    let end = name
        .char_indices()
        .find_map(|(i, c)| {
            units += c.len_utf16();
            (units > max_units).then_some(i)
        })
        .unwrap_or(name.len());
    name[..end].trim_end_matches(|c: char| c.is_whitespace() || c == '\'')
}

/// Exports a filled document to an XLSX workbook.
pub fn write_xlsx(doc: &PrintDocument, fonts: &FontSet, options: &XlsxOptions) -> crate::Result<Vec<u8>> {
    let sheets = book_sheets(doc);
    if !sheets.is_empty() {
        let mut zip = workbook_zip(Vec::new())?;
        let mut styles = Styles::new();
        let mut written = Vec::with_capacity(sheets.len());
        let book_links = book_page_links(&sheets);
        for (index, part) in sheets.iter().enumerate() {
            let (width, height, mut landscape) = part.format;
            // JasperReports 6.20.6 closes a marked XLSX sheet with the next part's
            // orientation, but uses the current part's paper size. In fixture 79 this
            // makes Installations landscape, while its grid and ODS page remain portrait.
            if part.marked {
                if let Some(next) = sheets.get(index + 1) {
                    landscape = next.format.2;
                }
            }
            let mut sheet = XlsxStream::start(
                zip,
                part.columns(),
                &part.name,
                (width, height, landscape),
                options.clone(),
                styles,
                index + 1,
            )?
            .office(&doc.office);
            sheet.anchors.push((page_anchor(index), "$A$1".into()));
            for page in part.pages {
                sheet.add_page(&page.items, fonts, Some(&book_links))?;
            }
            let info;
            (zip, styles, info) = sheet.finish_sheet()?;
            written.push(info);
        }
        write_workbook(&mut zip, &styles, &written)?;
        return zip.finish().map_err(io);
    }
    let mut columns = XlsxColumns::new();
    for page in &doc.pages {
        columns.add(&page.items);
    }
    let mut out =
        XlsxStream::new(Vec::new(), columns, &doc.name, doc.page_width, doc.page_height, doc.landscape, options.clone())?
            .office(&doc.office);
    for page in &doc.pages {
        out.add(&page.items, fonts)?;
    }
    out.finish()
}

impl grid::PageGrid<'_> {
    /// The style of the element whose corner cell is at (row, column).
    fn anchor_xf(&self, r: usize, c: usize, styles: &mut Styles, options: &XlsxOptions) -> usize {
        match &self.cells[r][c] {
            Cell::Element { node, style, .. } => styles.element(node, style, options).0,
            Cell::Empty(style) => styles.shape_xf(style, style.boxed),
            Cell::Occupied(..) => 0,
        }
    }
}

/// The border a line becomes (`JRXlsxExporter.exportLine`): one side of its cells, or their
/// diagonal for a line that is neither horizontal nor vertical.
pub(crate) fn line_border(w: i32, h: i32, pen: Pen, top_down: bool) -> Border {
    let mut b = [grid::NO_PEN; 4];
    let (top, left, bottom, right) = (0, 1, 2, 3);
    let side = if w as f32 / h as f32 > 1.0 {
        if h > 1 {
            return Border::Diagonal { up: !top_down, pen };
        }
        if top_down {
            top
        } else {
            bottom
        }
    } else {
        if w > 1 {
            return Border::Diagonal { up: !top_down, pen };
        }
        if top_down {
            left
        } else {
            right
        }
    };
    b[side] = pen;
    Border::Sides(Some(b))
}

/// The borders of a cell.
pub(crate) enum Border {
    Sides(Option<Sides>),
    Diagonal { up: bool, pen: Pen },
}

/// A small number as text, without the formatting machinery.
fn itoa(mut n: usize) -> String {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    String::from_utf8_lossy(&buf[i..]).into_owned()
}

/// Column letters: 0 → A, 25 → Z, 26 → AA.
pub(crate) fn column_name(mut i: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// Excel sheet names: at most 31 characters, none of `[]:*?/\`.
pub(crate) fn sheet_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if "[]:*?/\\".contains(c) { '_' } else { c }).take(31).collect();
    if clean.trim().is_empty() {
        "Sheet1".to_string()
    } else {
        clean
    }
}

/// Excel's paper size code for a page, when it is a standard size.
fn paper_size(w: i32, h: i32) -> Option<u32> {
    let (a, b) = (w.min(h), w.max(h));
    let near = |x: i32, y: i32| (a - x).abs() <= 1 && (b - y).abs() <= 1;
    [(612, 792, 1), (612, 1008, 5), (522, 756, 7), (842, 1190, 8), (595, 842, 9), (420, 595, 11), (729, 1032, 12), (516, 729, 13)]
        .iter()
        .find(|&&(x, y, _)| near(x, y))
        .map(|&(_, _, n)| n)
}

/// Like Java's `Float.toString` for the values written here (`2.0`, `6.6666665`).
fn java_float(v: f32) -> String {
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

/// A color as SpreadsheetML writes it: opaque alpha, then red, green and blue (`FF336699`).
fn argb(c: Color) -> String {
    format!("FF{}", hex(c))
}

fn hex(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\t' | '\r' => out.push(c),
            c if (c as u32) < 0x20 => {}
            // JasperReports writes the C1 control characters as question marks.
            '\u{80}'..='\u{9f}' => out.push('?'),
            c => out.push(c),
        }
    }
    out
}

/// The workbook's fonts, fills, borders, number formats and cell formats.
struct Styles {
    fonts: Vec<String>,
    borders: Vec<String>,
    fills: Vec<String>,
    numfmts: Vec<String>,
    xfs: Vec<String>,
    index: HashMap<String, usize>,
    /// Positions of fonts, borders and number formats by their XML.
    lookup: HashMap<String, usize>,
    /// The format of empty cells without a frame around them, the most common one.
    plain: Option<usize>,
    /// The currency symbol of the report's locale, for `¤` in number patterns.
    currency: Option<String>,
}

impl Styles {
    fn new() -> Styles {
        Styles {
            fonts: vec![
                "<font><sz val=\"11\"/><color theme=\"1\"/><name val=\"Calibri\"/><family val=\"2\"/><scheme val=\"minor\"/></font>"
                    .into(),
            ],
            borders: vec!["<border><left/><right/><top/><bottom/><diagonal/></border>".into()],
            fills: vec![
                "<fill><patternFill patternType=\"none\"/></fill>".into(),
                "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FFFFFFFF\"/></patternFill></fill>".into(),
            ],
            numfmts: Vec::new(),
            xfs: vec!["<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyAlignment=\"1\" applyProtection=\"1\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\"/>".into()],
            index: HashMap::new(),
            lookup: HashMap::new(),
            plain: None,
            currency: None,
        }
    }

    /// The position of `xml` in `list` (one of the lists above), adding it when new.
    fn intern(list: &mut Vec<String>, lookup: &mut HashMap<String, usize>, xml: String) -> usize {
        if let Some(&i) = lookup.get(&xml) {
            return i;
        }
        let i = match list.iter().position(|x| *x == xml) {
            Some(i) => i,
            None => {
                list.push(xml.clone());
                list.len() - 1
            }
        };
        lookup.insert(xml, i);
        i
    }

    /// The format and content of an element's corner cell.
    fn element(&mut self, node: &grid::Node<'_>, style: &CellStyle, options: &XlsxOptions) -> (usize, String) {
        match &node.what {
            What::Text(t) => self.text(t, style, options),
            What::Shape(e, ..) => {
                let border = match &e.shape {
                    Shape::Rectangle(pen) | Shape::Ellipse(pen) => Border::Sides(Some([pen.unwrap_or(grid::NO_PEN); 4])),
                    Shape::Line { pen, top_down } => line_border(node.w, node.h, *pen, *top_down),
                    Shape::Picture { .. } | Shape::Frame | Shape::Image { .. } => Border::Sides(style.boxed),
                };
                let border = match border {
                    Border::Sides(b) => self.border(b),
                    Border::Diagonal { up, pen } => self.diagonal(up, pen),
                };
                (self.xf(0, style.back.unwrap_or(Color::WHITE), border, 0, "wrapText=\"true\"", false), String::new())
            }
        }
    }

    fn diagonal(&mut self, up: bool, pen: Pen) -> usize {
        let diagonal = match border_style(pen) {
            Some(s) => format!("<diagonal style=\"{s}\"><color rgb=\"{}\"/></diagonal>", argb(pen.color)),
            None => "<diagonal></diagonal>".to_string(),
        };
        let attr = if up { "diagonalUp" } else { "diagonalDown" };
        let xml = format!("<border {attr}=\"1\"><left></left><right></right><top></top><bottom></bottom>{diagonal}</border>");
        Self::intern(&mut self.borders, &mut self.lookup, xml)
    }

    fn border(&mut self, boxed: Option<Sides>) -> usize {
        let Some([top, left, bottom, right]) = boxed else { return 0 };
        let side = |name: &str, p: Pen| match border_style(p) {
            Some(s) => format!("<{name} style=\"{s}\"><color rgb=\"{}\"/></{name}>", argb(p.color)),
            None => format!("<{name}><color rgb=\"{}\"/></{name}>", argb(p.color)),
        };
        let xml = format!(
            "<border>{}{}{}{}<diagonal></diagonal></border>",
            side("left", left),
            side("right", right),
            side("top", top),
            side("bottom", bottom)
        );
        Self::intern(&mut self.borders, &mut self.lookup, xml)
    }

    fn xf(&mut self, font: usize, back: Color, border: usize, numfmt: usize, alignment: &str, locked: bool) -> usize {
        let key = format!("{font}|{}|{border}|{numfmt}|{alignment}|{locked}", hex(back));
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        self.fills
            .push(format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{}\"/></patternFill></fill>", argb(back)));
        let fill = self.fills.len() - 1;
        self.xfs.push(format!(
            "<xf numFmtId=\"{numfmt}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" xfId=\"0\" applyAlignment=\"1\" applyProtection=\"1\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\"><alignment {alignment}/><protection hidden=\"false\" locked=\"{locked}\"/></xf>"
        ));
        let i = self.xfs.len() - 1;
        self.index.insert(key, i);
        i
    }

    /// Empty cells and cells of shapes (lines, rectangles, pictures).
    fn shape_xf(&mut self, style: &CellStyle, boxed: Option<Sides>) -> usize {
        let plain = style.back.is_none() && boxed.is_none();
        if let (true, Some(xf)) = (plain, self.plain) {
            return xf;
        }
        let border = self.border(boxed);
        let xf = self.xf(0, style.back.unwrap_or(Color::WHITE), border, 0, "wrapText=\"true\"", false);
        if plain {
            self.plain = Some(xf);
        }
        xf
    }

    /// The format and content of a text cell.
    fn text(&mut self, t: &CellInfo, style: &CellStyle, options: &XlsxOptions) -> (usize, String) {
        let f = &t.font;
        let font = Self::intern(
            &mut self.fonts,
            &mut self.lookup,
            format!(
                // The order of CT_Font, as Open XML validators check it.
                "<font><b val=\"{}\"/><i val=\"{}\"/><strike val=\"{}\"/><u val=\"{}\"/><sz val=\"{}\"/><color rgb=\"{}\"/><name val=\"{}\"/><family val=\"2\"/></font>",
                f.bold,
                f.italic,
                f.strike,
                if f.underline { "single" } else { "none" },
                java_float(f.size),
                argb(t.color),
                escape(&f.name)
            ),
        );
        let border = self.border(style.boxed);
        // Rotated text is aligned in the turned box: a left-rotated text starts at the bottom.
        let along = |start: &'static str, end: &'static str| match t.halign {
            HAlign::Left => start,
            HAlign::Center => "center",
            HAlign::Right => end,
            HAlign::Justified => "justify",
        };
        let across = |top: &'static str, bottom: &'static str| match t.valign {
            VAlign::Top => top,
            VAlign::Middle => "center",
            VAlign::Bottom => bottom,
        };
        let (horizontal, vertical) = match t.rotation {
            Rotation::Left => (across("left", "right"), along("bottom", "top")),
            Rotation::Right => (across("right", "left"), along("top", "bottom")),
            _ => (along("left", "right"), across("top", "bottom")),
        };
        let rotation = match t.rotation {
            Rotation::Left => " textRotation=\"90\"",
            Rotation::Right => " textRotation=\"180\"",
            _ => "",
        };
        let alignment = format!("wrapText=\"true\" horizontal=\"{horizontal}\" vertical=\"{vertical}\"{rotation}");
        let hints = t.hints.as_deref();
        let formula = hints.and_then(|h| h.formula.as_deref());
        let number = t.number.filter(|n| (options.detect_cell_type || formula.is_some()) && n.is_finite());
        let numfmt = match (number, hints.and_then(|h| h.xls_pattern.as_deref()), &t.pattern) {
            (Some(_), Some(code), _) => Self::intern(&mut self.numfmts, &mut self.lookup, code.to_string()) + FIRST_NUMFMT,
            (Some(_), None, Some(p)) => self.numfmt(p),
            _ => 0,
        };
        let back = style.back.unwrap_or(Color::WHITE);
        let xf = self.xf(font, back, border, numfmt, &alignment, true);
        let content = match (formula, number) {
            (Some(f), Some(n)) => format!("<f>{}</f><v>{}</v>", escape(f), java_double(n)),
            (Some(f), None) => format!("<f>{}</f>", escape(f)),
            (None, Some(n)) => format!("<v>{}</v>", java_double(n)),
            (None, None) => match () {
                _ if t.text.is_empty() => String::new(),
                _ if t.runs.is_empty() => format!("<is><r>\n<t xml:space=\"preserve\">{}</t></r>\n</is>", escape(&t.text)),
                _ => rich_runs(t),
            },
        };
        (xf, content)
    }

    fn numfmt(&mut self, pattern: &str) -> usize {
        let code = crate::office::excel_number_format(pattern, self.currency.as_deref());
        let i = Self::intern(&mut self.numfmts, &mut self.lookup, code);
        FIRST_NUMFMT + i
    }

    fn xml(&self) -> String {
        let mut s = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\n<numFmts>\n<numFmt numFmtId=\"0\" formatCode=\"General\"/>\n",
        );
        for (i, code) in self.numfmts.iter().enumerate() {
            let _ = writeln!(s, "<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", FIRST_NUMFMT + i, escape(code));
        }
        s.push_str("</numFmts>\n<fonts>\n");
        for f in &self.fonts {
            s.push_str(f);
            s.push('\n');
        }
        s.push_str("</fonts>\n<fills>\n");
        for f in &self.fills {
            s.push_str(f);
            s.push('\n');
        }
        s.push_str("</fills>\n<borders>\n");
        for b in &self.borders {
            s.push_str(b);
            s.push('\n');
        }
        s.push_str("</borders>\n<cellStyleXfs count=\"1\"><xf/></cellStyleXfs>\n<cellXfs>\n");
        for x in &self.xfs {
            s.push_str(x);
            s.push('\n');
        }
        s.push_str("</cellXfs>\n<dxfs count=\"0\"/><tableStyles count=\"0\" defaultTableStyle=\"TableStyleMedium9\" defaultPivotStyle=\"PivotStyleLight16\"/>\n</styleSheet>\n");
        s
    }
}

/// A styled or HTML text as rich-text runs, each with its font (`XlsxRunHelper`).
fn rich_runs(t: &CellInfo) -> String {
    let mut out = String::from("<is>");
    for run in &t.runs {
        let Some(text) = t.text.get(run.start..run.end) else { continue };
        let st = &run.style;
        let f = &st.font;
        // The order of CT_RPrElt as Open XML validators check it: the font, bold, italic and
        // strike, then the color and size, then underline and the vertical alignment.
        let _ = writeln!(out, "<r>\n       <rPr>\n        <rFont val=\"{}\"/>", escape(&f.name));
        for (on, tag) in [(f.bold, "<b val=\"true\"/>"), (f.italic, "<i val=\"true\"/>"), (f.strike, "<strike val=\"true\"/>")] {
            if on {
                let _ = writeln!(out, "        {tag}");
            }
        }
        let _ = writeln!(out, "        <color rgb=\"{}\" />\n        <sz val=\"{}\" />", argb(st.color), java_float(f.size));
        for (on, tag) in [
            (f.underline, "<u val=\"single\"/>"),
            (st.script == Script::Super, "<vertAlign val=\"superscript\" />"),
            (st.script == Script::Sub, "<vertAlign val=\"subscript\" />"),
        ] {
            if on {
                let _ = writeln!(out, "        {tag}");
            }
        }
        let _ = writeln!(out, "       </rPr>\n<t xml:space=\"preserve\">{}</t></r>", escape(text));
    }
    out.push_str("</is>");
    out
}

/// A cell reference with `$` before its column and its row (`$A$1`).
fn absolute_cell(cell: &str) -> String {
    let split = cell.find(|c: char| c.is_ascii_digit()).unwrap_or(cell.len());
    format!("${}${}", &cell[..split], &cell[split..])
}

/// The XLSX border style of a pen (`XlsxBorderInfo.borderStyle`).
fn border_style(p: Pen) -> Option<&'static str> {
    if p.width <= 0.0 {
        return None;
    }
    Some(match p.style {
        LineStyle::Double => "double",
        LineStyle::Dotted => "dotted",
        LineStyle::Dashed if p.width >= 1.0 => "mediumDashed",
        LineStyle::Dashed => "dashed",
        LineStyle::Solid if p.width >= 2.0 => "thick",
        LineStyle::Solid if p.width >= 1.0 => "medium",
        LineStyle::Solid if p.width >= 0.5 => "thin",
        LineStyle::Solid => "hair",
    })
}

/// The first number format of a workbook's own (those before are Excel's).
const FIRST_NUMFMT: usize = 164;

/// Like Java's `Double.toString` for ordinary values (`3885.0`, `0.25`).
fn java_double(v: f64) -> String {
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') {
        s
    } else {
        format!("{s}.0")
    }
}

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n  <Default Extension=\"gif\" ContentType=\"image/gif\"/>\n  <Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\n  <Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>\n  <Default Extension=\"png\" ContentType=\"image/png\"/>\n  <Default Extension=\"tiff\" ContentType=\"image/tiff\"/>\n  <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n  <Default Extension=\"xml\" ContentType=\"application/xml\"/>\n  <Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>\n  <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\n  <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\n  <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\n  <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\n  <Override PartName=\"/xl/drawings/drawing1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/>\n</Types>\n";

const ROOT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/> \n<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>\n<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\n</Relationships>\n";

const CORE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<coreProperties xmlns=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n</coreProperties>\n";

const WORKBOOK_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Id=\"rIdSt\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\n <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\n</Relationships>\n";

const SHEET_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Id=\"rIdDr1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing\" Target=\"../drawings/drawing1.xml\"/>\n</Relationships>\n";

/// Images placed over the cells they cover (`JRXlsxExporter.exportImage`). Charts and
/// barcodes are drawn into images first.
struct Pictures {
    anchors: String,
    /// Media files: name and bytes, each image once.
    media: Vec<(String, Vec<u8>)>,
    names: HashMap<usize, String>,
    /// The native charts of the sheet.
    charts: Vec<crate::chart::native::NativeChart>,
}

impl Pictures {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        fonts: &FontSet,
        e: &ElementInfo,
        drawn: &[PrintItem],
        w: i32,
        h: i32,
        col: usize,
        row: usize,
        cols: usize,
        rows: usize,
        page: usize,
    ) {
        // The image sits inside the padding, or inside the border when that is wider.
        let b = e.boxed.unwrap_or_else(|| BoxStyle::plain(e.fore));
        let pad = |p: f32, pen: Pen| (p.round() as i32).max(border_correction(pen));
        let (top, left) = (pad(b.padding.top, b.top), pad(b.padding.left, b.left));
        let (bottom, right) = (pad(b.padding.bottom, b.bottom), pad(b.padding.right, b.right));
        let aw = (w - left - right).max(0) as f64;
        let ah = (h - top - bottom).max(0) as f64;
        // A chart Excel can draw is a native chart over the cells it covers.
        if let Some(chart) = crate::ooxml::native_chart(e, drawn) {
            if aw > 0.0 && ah > 0.0 {
                self.charts.push(chart.clone());
                let k = self.charts.len();
                let id = CHART_ID_BASE - k;
                let descr = crate::ooxml::descr(crate::ooxml::alt_of(e, drawn).as_deref());
                let emu = |pt: i32| pt * 12700;
                let _ = write!(
                    self.anchors,
                    "<xdr:twoCellAnchor editAs=\"oneCell\">\n<xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:from>\n<xdr:to><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>\n<xdr:graphicFrame macro=\"\">\n<xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"Chart {k}\"{descr}/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>\n<xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm>\n<a:graphic><a:graphicData uri=\"{}\">{}</a:graphicData></a:graphic>\n</xdr:graphicFrame>\n<xdr:clientData/>\n</xdr:twoCellAnchor>\n",
                    emu(left),
                    emu(top),
                    col + cols,
                    row + rows,
                    crate::ooxml::chart::CHART_NS,
                    crate::ooxml::chart::chart_ref(&crate::ooxml::chart_rel_id(k))
                );
            }
            return;
        }
        let (name, scale, halign, valign, nw, nh) = match &e.shape {
            Shape::Image { data: Some(data), scale, halign, valign } => {
                let Some(name) = self.media_name(data, page) else { return };
                // An SVG at its exact size.
                let (nw, nh) = match &data.pixels {
                    Pixels::Svg(svg) => (svg.tree.size().width() as f64, svg.tree.size().height() as f64),
                    _ => (data.width as f64, data.height as f64),
                };
                (name, *scale, *halign, *valign, nw, nh)
            }
            Shape::Picture { symbol } if aw > 0.0 && ah > 0.0 => {
                // A barcode's picture is its symbol, which keeps its shape in the cells.
                let (pw, ph, scale) = match symbol {
                    Some((sw, sh)) if *sw > 0.0 && *sh > 0.0 => {
                        let k = (aw / sw).min(ah / sh);
                        (sw * k, sh * k, ScaleImage::RetainShape)
                    }
                    _ => (aw, ah, ScaleImage::FillFrame),
                };
                let area = [e.x + left as f32, e.y + top as f32, pw as f32, ph as f32];
                let Some(png) = crate::raster::render_png(drawn, fonts, area, PICTURE_SCALE) else { return };
                let name = format!("img_0_{page}_{}.png", self.media.len());
                self.media.push((name.clone(), png));
                match symbol {
                    // A drawing of whole pixels (Barbecue): Jasper cuts both fitted sides to whole
                    // points, floating-point error included.
                    Some((sw, sh)) if sw.fract() == 0.0 && sh.fract() == 0.0 && *sw > 0.0 && *sh > 0.0 => {
                        let k = (aw / sw).min(ah / sh);
                        (name, ScaleImage::Clip, HAlign::Left, VAlign::Top, (sw * k).trunc(), (sh * k).trunc())
                    }
                    _ => (name, scale, HAlign::Left, VAlign::Top, pw, ph),
                }
            }
            _ => return,
        };
        let xa = match halign {
            HAlign::Center => 0.5,
            HAlign::Right => 1.0,
            _ => 0.0,
        };
        let ya = match valign {
            VAlign::Middle => 0.5,
            VAlign::Bottom => 1.0,
            VAlign::Top => 0.0,
        };
        // Insets of the image from the cell area, in thousandths of a percent (negative when
        // the image overflows and is clipped).
        let share = |gap: f64, of: f64| if of > 0.0 { (gap / of * 100_000.0) as i64 } else { 0 };
        let (l, t, r, bt) = match scale {
            ScaleImage::FillFrame => (0, 0, 0, 0),
            ScaleImage::Clip => (
                share(xa * (aw - nw), aw),
                share(ya * (ah - nh), ah),
                share((1.0 - xa) * (aw - nw), aw),
                share((1.0 - ya) * (ah - nh), ah),
            ),
            ScaleImage::RetainShape => {
                // The fitted size is in whole points.
                // (Within a hair of a whole point counts as that point: an SVG's size is
                // known to single precision only.)
                if nh > 0.0 && ah > 0.0 && nw / nh > aw / ah {
                    let fit = (aw * nh / nw + 1e-4).trunc();
                    (0, share(ya * (ah - fit), ah), 0, share((1.0 - ya) * (ah - fit), ah))
                } else {
                    let fit = if nh > 0.0 { (ah * nw / nh + 1e-4).trunc() } else { aw };
                    (share(xa * (aw - fit), aw), 0, share((1.0 - xa) * (aw - fit), aw), 0)
                }
            }
        };
        let emu = |pt: i32| pt * 12700;
        let id = self.media.len() * 1000 + self.anchors.len() % 1000 + 1;
        let descr = crate::ooxml::descr(crate::ooxml::alt_of(e, drawn).as_deref());
        let _ = write!(
            self.anchors,
            "<xdr:twoCellAnchor editAs=\"oneCell\">\n<xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:from>\n<xdr:to><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:to>\n<xdr:pic>\n<xdr:nvPicPr><xdr:cNvPr id=\"{id}\" name=\"Picture\"{descr}>\n</xdr:cNvPr><xdr:cNvPicPr/></xdr:nvPicPr>\n<xdr:blipFill>\n<a:blip r:embed=\"{name}\"/><a:srcRect/><a:stretch><a:fillRect l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{bt}\"/></a:stretch>\n</xdr:blipFill>\n<xdr:spPr>\n  <a:xfrm rot=\"0\">\n    <a:off x=\"0\" y=\"0\"/>\n    <a:ext cx=\"0\" cy=\"0\"/>  </a:xfrm>\n<a:prstGeom prst=\"rect\"></a:prstGeom>\n</xdr:spPr>\n</xdr:pic>\n<xdr:clientData/>\n</xdr:twoCellAnchor>\n",
            emu(left),
            emu(top),
            col + cols,
            -emu(right),
            row + rows,
            -emu(bottom),
        );
    }

    /// The media file of an image, written once however often it is used.
    fn media_name(&mut self, data: &ImageData, page: usize) -> Option<String> {
        if let Some(n) = self.names.get(&data.id) {
            return Some(n.clone());
        }
        let (ext, bytes) = match &data.pixels {
            Pixels::Jpeg { data, .. } => ("jpg", data.clone()),
            Pixels::Raw { samples, gray, alpha } => {
                ("png", encode_png(data.width, data.height, samples, *gray, alpha.as_deref())?)
            }
            Pixels::Svg(svg) => {
                let (w, h) = crate::svg::picture_size(&svg.tree);
                ("png", crate::svg::png(&svg.tree, w, h)?)
            }
        };
        let name = format!("img_0_{page}_{}.{ext}", self.media.len());
        self.media.push((name.clone(), bytes));
        self.names.insert(data.id, name.clone());
        Some(name)
    }

    fn drawing(&self) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<xdr:wsDr\n xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\"\n xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"\n xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\n{}</xdr:wsDr>",
            self.anchors
        )
    }

    fn rels(&self, prefix: &str, sheet: usize) -> String {
        let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n");
        for (name, _) in &self.media {
            let _ = writeln!(
                s,
                " <Relationship Id=\"{name}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/{prefix}{name}\"/>"
            );
        }
        for k in 1..=self.charts.len() {
            let _ = writeln!(
                s,
                " <Relationship Id=\"{}\" Type=\"{}\" Target=\"../charts/chart{sheet}_{k}.xml\"/>",
                crate::ooxml::chart_rel_id(k),
                crate::ooxml::chart::CHART_REL
            );
        }
        s.push_str("</Relationships>\n");
        s
    }
}

/// Pixels per point of the pictures drawn for charts and barcodes.
const PICTURE_SCALE: f32 = 2.0;

/// Identifiers of charts in a sheet's drawing count down from here, far from the pictures'.
const CHART_ID_BASE: usize = 2_000_000_000;

/// Room an image leaves for its border (`ExcelAbstractExporter.getImageBorderCorrection`).
fn border_correction(pen: Pen) -> i32 {
    if pen.width <= 0.0 {
        0
    } else if pen.width >= 2.0 {
        2
    } else {
        1
    }
}

/// Encodes decoded samples (gray or RGB, optional alpha) as PNG.
pub(crate) fn encode_png(width: u32, height: u32, samples: &[u8], gray: bool, alpha: Option<&[u8]>) -> Option<Vec<u8>> {
    let channels = if gray { 1 } else { 3 };
    let (color, data) = match alpha {
        None => (if gray { png::ColorType::Grayscale } else { png::ColorType::Rgb }, samples.to_vec()),
        Some(a) => {
            let mut out = Vec::with_capacity(samples.len() + a.len());
            for (px, &alpha) in samples.chunks(channels).zip(a) {
                out.extend_from_slice(px);
                out.push(alpha);
            }
            (if gray { png::ColorType::GrayscaleAlpha } else { png::ColorType::Rgba }, out)
        }
    };
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, width, height);
        enc.set_color(color);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().ok()?;
        w.write_image_data(&data).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Our workbook parts for a fixture, next to the ones JasperReports 6.20 wrote for it
    /// (kept in `fixtures/<name>/jasper-xlsx/`, so this runs without Java).
    fn check_fixture(name: &str) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
        let read = |f: &str| std::fs::read_to_string(dir.join(f));
        let template = read("report.jrxml").unwrap();
        let rows: serde_json::Value =
            read("data.json").map(|t| serde_json::from_str(&t).unwrap()).unwrap_or(serde_json::json!([]));
        let params: serde_json::Value =
            read("params.json").map(|t| serde_json::from_str(&t).unwrap()).unwrap_or(serde_json::json!({}));
        let mut r = crate::Renderer::new().resource_dir(&dir).now(crate::data::parse_datetime("2026-01-15T10:30:00").unwrap());
        let report = crate::parse(&template).unwrap();
        let records = crate::data::records_from_json(&report, &rows).unwrap();
        let params = crate::params_from_json(&report, &params).unwrap();
        let doc = r.fill(&report, &records, params).unwrap();
        let parts = crate::zip::tests::read(&write_xlsx(&doc, &r.fonts, &XlsxOptions::default()).unwrap());
        for (part, file) in [("xl/worksheets/sheet1.xml", "sheet1.xml"), ("xl/styles.xml", "styles.xml")] {
            let ours = parts.iter().find(|(n, _)| n == part).map(|(_, d)| canonical(&String::from_utf8_lossy(d)));
            let theirs = canonical(&read(&format!("jasper-xlsx/{file}")).unwrap());
            assert!(ours.as_deref() == Some(theirs.as_str()), "{name}: {part} differs from JasperReports'");
        }
        let csv = crate::csv::write_csv(&doc, &Default::default());
        assert_eq!(csv, read("jasper-xlsx/report.csv").unwrap(), "{name}: CSV differs from JasperReports'");
    }

    /// SpreadsheetML as JasperReports writes it and as ferroreport does (#298) in one form:
    /// opaque ARGB colors (`FF336699`) as RGB, and the properties of fonts and of rich text runs
    /// in one order, so that only differences that show remain.
    fn canonical(xml: &str) -> String {
        let mut out = String::with_capacity(xml.len());
        let mut rest = xml;
        while let Some(i) = rest.find("rgb=\"FF") {
            let digits = &rest[i + 7..];
            let hex = digits.len() >= 7 && digits[..6].chars().all(|c| c.is_ascii_hexdigit()) && digits.as_bytes()[6] == b'"';
            out.push_str(&rest[..i + 5]);
            rest = if hex { &rest[i + 7..] } else { &rest[i + 5..] };
        }
        out.push_str(rest);
        for (open, close) in [("<font>", "</font>"), ("<rPr>", "</rPr>")] {
            let mut sorted = String::with_capacity(out.len());
            let mut rest = out.as_str();
            while let Some(i) = rest.find(open) {
                let Some(j) = rest[i..].find(close) else { break };
                sorted.push_str(&rest[..i + open.len()]);
                let inner = &rest[i + open.len()..i + j];
                let mut children: Vec<String> = inner
                    .split('<')
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .map(|c| format!("<{}", c.replace(" />", "/>")))
                    .collect();
                children.sort();
                sorted.push_str(&children.concat());
                sorted.push_str(close);
                rest = &rest[i + j + close.len()..];
            }
            sorted.push_str(rest);
            out = sorted;
        }
        out
    }

    #[test]
    fn styles_are_valid_spreadsheetml() {
        // #298: colors with their alpha, and font properties in the schema's order.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/08-styles-and-shapes");
        let template = std::fs::read_to_string(dir.join("report.jrxml")).unwrap();
        let rows: serde_json::Value = std::fs::read_to_string(dir.join("data.json"))
            .map(|t| serde_json::from_str(&t).unwrap())
            .unwrap_or(serde_json::json!([]));
        let xlsx = crate::Renderer::new()
            .resource_dir(&dir)
            .render_json_as(&template, &rows, &serde_json::json!({}), crate::Format::Xlsx)
            .unwrap();
        let parts = crate::zip::tests::read(&xlsx);
        let styles = String::from_utf8_lossy(&parts.iter().find(|(n, _)| n == "xl/styles.xml").unwrap().1).to_string();
        for color in styles.split("rgb=\"").skip(1) {
            let value = color.split('"').next().unwrap();
            assert!(value.len() == 8 && value.starts_with("FF"), "{value}");
        }
        for font in styles.split("<font>").skip(2) {
            let font = font.split("</font>").next().unwrap();
            let order = ["<b ", "<i ", "<strike ", "<u ", "<sz ", "<color ", "<name ", "<family "];
            let at: Vec<usize> = order.iter().map(|t| font.find(t).unwrap_or_else(|| panic!("{t} in {font}"))).collect();
            assert!(at.windows(2).all(|w| w[0] < w[1]), "{font}");
        }
        assert_eq!(
            canonical("<font><sz val=\"9\"/><b val=\"true\"/><color rgb=\"FF00FF00\"/></font>"),
            canonical("<font><b val=\"true\"/><color rgb=\"00FF00\"/><sz val=\"9\"/></font>")
        );
    }

    #[test]
    fn invoice_matches_jasper() {
        check_fixture("02-invoice");
    }

    #[test]
    fn shapes_match_jasper() {
        check_fixture("08-styles-and-shapes");
    }

    #[test]
    fn markup_matches_jasper() {
        check_fixture("21-markup");
    }

    #[test]
    fn table_groups_match_jasper() {
        check_fixture("28-table-groups");
    }

    #[test]
    fn crosstab_matches_jasper() {
        check_fixture("30-crosstab");
    }

    #[test]
    fn table_box_matches_jasper() {
        // The box of a table or list goes to the cells on its edges, its background to the
        // cells inside it.
        check_fixture("69-table-box");
    }

    #[test]
    fn column_names() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }

    #[test]
    fn floats_print_like_java() {
        assert_eq!(java_float(40.0 / 6.0), "6.6666665");
        assert_eq!(java_float(2.0), "2.0");
        assert_eq!(java_float(9.0), "9.0");
    }
}
