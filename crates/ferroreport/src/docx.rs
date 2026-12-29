//! Word export (DOCX), laid out like JasperReports' `JRDocxExporter`: each page is a table
//! whose columns and rows are cut at the edges of the page's elements, every element takes the
//! cells between its edges, and pages after the first start on a new page.
//!
//! Texts keep their fonts, colors, alignment, padding, borders and backgrounds; pictures,
//! charts and barcodes are embedded as pictures; rectangles and lines become cell backgrounds
//! and borders. Pages are written as they are filled.

use crate::fonts::FontSet;
use crate::grid::{self, Cell, CellStyle, Nature, Node, What};
use crate::image::{ImageData, Pixels};
use crate::model::{Color, HAlign, LineStyle, Pen, Rotation, VAlign};
use crate::ooxml::Media;
use crate::paragraph::{TabAlign, TextParagraph};
use crate::print::{CellInfo, PrintItem, Shape};
use crate::xlsx::escape;
use crate::zip::ZipStream;
use std::collections::HashMap;
use std::fmt::Write as _;

const NATURE: Nature = Nature { span: true, texts_only: false };

/// Pixels per point of the pictures drawn for charts and barcodes.
pub(crate) const PICTURE_SCALE: f32 = 2.0;

/// The longest side of a Word page (`ST_TwipsMeasure` of `w:pgSz`: 22 inches).
pub(crate) const MAX_PAGE_TWIPS: i32 = 31_680;

fn io(e: std::io::Error) -> crate::Error {
    crate::Error::Io(e.to_string())
}

/// Writes a Word document page by page.
pub struct DocxStream<W: std::io::Write> {
    zip: ZipStream<W>,
    page_width: f32,
    page_height: f32,
    landscape: bool,
    title: String,
    pages: usize,
    media: Media,
    /// A drawing is unique even when several drawings share one media part.
    drawings: usize,
    buf: String,
    /// The links and anchors of the page being written, by where their element starts.
    links: HashMap<(i32, i32), std::sync::Arc<crate::print::LinkInfo>>,
    /// Bookmarks written so far (each has a number).
    bookmarks: usize,
}

impl<W: std::io::Write> DocxStream<W> {
    pub fn new(out: W, title: &str, page_width: f32, page_height: f32, landscape: bool) -> crate::Result<DocxStream<W>> {
        let mut zip = ZipStream::new(out);
        zip.begin("word/document.xml").map_err(io)?;
        zip.write(DOCUMENT_HEAD.as_bytes()).map_err(io)?;
        Ok(DocxStream {
            zip,
            page_width,
            page_height,
            landscape,
            title: title.to_string(),
            pages: 0,
            links: HashMap::new(),
            bookmarks: 0,
            media: Media::default(),
            drawings: 0,
            buf: String::new(),
        })
    }

    /// Ends the document and writes the rest of the package.
    pub fn finish(mut self) -> crate::Result<W> {
        // Word's pages are at most 22 inches on a side (a report filled without pages is taller).
        let (w, h) = (twips(self.page_width).min(MAX_PAGE_TWIPS), twips(self.page_height).min(MAX_PAGE_TWIPS));
        let orient = if self.landscape { "landscape" } else { "portrait" };
        let tail = format!(
            "  <w:sectPr>\n   <w:pgSz w:w=\"{w}\" w:h=\"{h}\" w:orient=\"{orient}\"/>\n   <w:pgMar w:top=\"0\" w:right=\"0\" w:bottom=\"0\" w:left=\"0\" w:header=\"0\" w:footer=\"0\" w:gutter=\"0\"/>\n   <w:docGrid w:linePitch=\"360\"/>\n  </w:sectPr>\n </w:body>\n</w:document>\n"
        );
        // The paragraph a document ends with, as small as it can be.
        self.zip
            .write(b"  <w:p><w:pPr><w:pStyle w:val=\"EMPTY_CELL_STYLE\"/><w:spacing w:line=\"20\" w:lineRule=\"exact\"/></w:pPr></w:p>\n")
            .map_err(io)?;
        self.zip.write(tail.as_bytes()).map_err(io)?;
        self.zip.end().map_err(io)?;

        let mut rels = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\n <Relationship Id=\"rIdSettings\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>\n",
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
        self.zip.add("word/styles.xml", STYLES.as_bytes()).map_err(io)?;
        self.zip.add("word/settings.xml", SETTINGS.as_bytes()).map_err(io)?;
        self.media.write_charts(&mut self.zip, "word")?;
        let types = CONTENT_TYPES.replace("</Types>", &format!("{}</Types>", self.media.chart_types("word")));
        self.zip.add("[Content_Types].xml", types.as_bytes()).map_err(io)?;
        self.zip.add("_rels/.rels", crate::ooxml::root_rels("word/document.xml").as_bytes()).map_err(io)?;
        self.zip.add("docProps/core.xml", crate::ooxml::core_xml(&self.title).as_bytes()).map_err(io)?;
        self.zip.add("docProps/app.xml", crate::ooxml::APP.as_bytes()).map_err(io)?;
        self.zip.finish().map_err(io)
    }

    fn page_xml(&mut self, items: &[PrintItem], fonts: &FontSet) {
        let nodes = grid::nodes(items);
        let width = self.page_width.round() as i32;
        let height = self.page_height.round() as i32;
        // Each page has its own columns.
        let mut xcuts = grid::x_cuts(std::slice::from_ref(&nodes), width, NATURE);
        let g = grid::layout(&nodes, &mut xcuts, height, NATURE);
        let mut found = Vec::new();
        crate::xlsx::links(items, &mut found);
        self.links = found.into_iter().map(|l| ((l.x.round() as i32, l.y.round() as i32), l)).collect();
        let mut out = std::mem::take(&mut self.buf);
        out.clear();
        // Pages after the first start on a new page: a paragraph of almost no height breaks
        // it (and keeps the tables of two pages from being taken as one).
        if self.pages > 0 {
            out.push_str("  <w:p><w:pPr><w:pStyle w:val=\"EMPTY_CELL_STYLE\"/><w:spacing w:line=\"20\" w:lineRule=\"exact\"/></w:pPr><w:r><w:br w:type=\"page\"/></w:r></w:p>\n");
        }
        let _ =
            write!(out, "  <w:tbl>\n   <w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>", width * 20);
        out.push_str("<w:tblCellMar><w:left w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr>\n   <w:tblGrid>");
        for c in 0..xcuts.spans() {
            let _ = write!(out, "<w:gridCol w:w=\"{}\"/>", xcuts.size(c) * 20);
        }
        out.push_str("</w:tblGrid>\n");
        // Rows below the last thing on the page are left out: pages are separated by page
        // breaks, and a table as tall as the page would push what follows onto another.
        let last = g
            .cells
            .iter()
            .rposition(|row| row.iter().any(|c| !matches!(c, Cell::Empty(s) if *s == CellStyle::default())))
            .unwrap_or(0);
        for (ri, cells) in g.cells.iter().enumerate().take(last + 1) {
            let _ = writeln!(
                out,
                "   <w:tr><w:trPr><w:cantSplit/><w:trHeight w:hRule=\"exact\" w:val=\"{}\"/></w:trPr>",
                g.rows.size(ri) * 20
            );
            let mut ci = 0;
            while ci < cells.len() {
                let span = match &cells[ci] {
                    Cell::Empty(style) => {
                        out.push_str("    <w:tc><w:tcPr>");
                        cell_style(&mut out, style, None);
                        out.push_str("</w:tcPr>");
                        empty_paragraph(&mut out);
                        out.push_str("</w:tc>\n");
                        1
                    }
                    Cell::Element { node, rows, cols, style } => {
                        out.push_str("    <w:tc><w:tcPr>");
                        if *cols > 1 {
                            let _ = write!(out, "<w:gridSpan w:val=\"{cols}\"/>");
                        }
                        if *rows > 1 {
                            out.push_str("<w:vMerge w:val=\"restart\"/>");
                        }
                        let w = (xcuts.offsets[ci + cols] - xcuts.offsets[ci]) as f32;
                        let h = (g.rows.offsets[ri + rows] - g.rows.offsets[ri]) as f32;
                        self.element(&mut out, node, style, w, h, fonts);
                        out.push_str("</w:tc>\n");
                        *cols
                    }
                    Cell::Occupied(r0, c0) if *c0 == ci && *r0 < ri => {
                        // Below an element's first row: the rest of a vertical merge.
                        let (cols, style) = match &g.cells[*r0][*c0] {
                            Cell::Element { cols, style, .. } => (*cols, style.clone()),
                            _ => (1, CellStyle::default()),
                        };
                        out.push_str("    <w:tc><w:tcPr>");
                        if cols > 1 {
                            let _ = write!(out, "<w:gridSpan w:val=\"{cols}\"/>");
                        }
                        out.push_str("<w:vMerge/>");
                        cell_style(&mut out, &style, None);
                        out.push_str("</w:tcPr><w:p><w:pPr><w:pStyle w:val=\"EMPTY_CELL_STYLE\"/></w:pPr></w:p></w:tc>\n");
                        cols
                    }
                    // Covered by an element starting in a column to the left: spanned.
                    Cell::Occupied(..) => 1,
                };
                ci += span.max(1);
            }
            out.push_str("   </w:tr>\n");
        }
        out.push_str("  </w:tbl>\n");
        // The page's own bookmark (what links to a page lead to), in its first paragraph.
        if let Some(at) = out.find("</w:pPr>") {
            let mark = self.bookmark(&format!("JR_PAGE_ANCHOR_0_{}", self.pages + 1));
            out.insert_str(at + "</w:pPr>".len(), &mark);
        }
        self.buf = out;
    }

    /// The properties and content of an element's cell (its `<w:tcPr>` is open).
    fn element(&mut self, out: &mut String, node: &Node<'_>, style: &CellStyle, w: f32, h: f32, fonts: &FontSet) {
        match &node.what {
            What::Text(t) => {
                cell_style(out, style, Some(t));
                out.push_str("</w:tcPr>");
                let link = self.links.get(&(node.x, node.y)).cloned();
                let mark = link.as_ref().and_then(|l| l.anchor.as_deref()).map(|a| self.bookmark(&crate::xlsx::excel_name(a)));
                let field = link.as_ref().and_then(|l| l.target.as_ref()).map(|target| hyperlink_field(target, l_tooltip(&link)));
                text_paragraphs(out, t, node.paragraph, mark.as_deref(), field.as_deref());
            }
            What::Shape(e, _, drawn) => {
                let mut style = style.clone();
                match &e.shape {
                    // A rectangle: its background, its pen as the borders.
                    Shape::Rectangle(pen) => {
                        if let Some(p) = pen.filter(|p| p.width > 0.0) {
                            style.boxed = Some([p; 4]);
                        }
                    }
                    // A line: a border on the side it runs along.
                    Shape::Line { pen, .. } => {
                        let none = Pen { width: 0.0, ..*pen };
                        style.boxed = Some(if node.w >= node.h { [*pen, none, none, none] } else { [none, *pen, none, none] });
                        style.back = None;
                    }
                    _ => {}
                }
                cell_style(out, &style, None);
                // A picture sits in its cell where the image is aligned.
                let (jc, v) = match &e.shape {
                    Shape::Image { halign, valign, .. } => (*halign, *valign),
                    _ => (HAlign::Left, VAlign::Top),
                };
                let v = match v {
                    VAlign::Middle => "center",
                    VAlign::Bottom => "bottom",
                    VAlign::Top => "top",
                };
                let _ = write!(out, "<w:vAlign w:val=\"{v}\"/>");
                out.push_str("</w:tcPr>");
                let jc = match jc {
                    HAlign::Center => "<w:jc w:val=\"center\"/>",
                    HAlign::Right => "<w:jc w:val=\"right\"/>",
                    _ => "",
                };
                let alt = crate::ooxml::alt_of(e, drawn);
                // A chart Word can draw is a native chart; any other picture is an image.
                let native = crate::ooxml::native_chart(e, drawn).filter(|_| w > 0.0 && h > 0.0);
                if let Some(chart) = native {
                    let n = self.media.chart(&chart);
                    let _ = write!(out, "<w:p><w:pPr><w:pStyle w:val=\"Base\"/>{jc}</w:pPr><w:r>");
                    self.drawings += 1;
                    chart_drawing(out, n, self.drawings, e.w, e.h, alt.as_deref());
                    out.push_str("</w:r></w:p>");
                    return;
                }
                let picture = match &e.shape {
                    Shape::Image { data: Some(data), .. } => self.media.image(data).map(|n| (n, fit(data, &e.shape, w, h))),
                    Shape::Picture { .. } if w > 0.0 && h > 0.0 => {
                        let area = [e.x, e.y, e.w, e.h];
                        crate::raster::render_png(drawn, fonts, area, PICTURE_SCALE).map(|png| (self.media.png(png), (e.w, e.h)))
                    }
                    _ => None,
                };
                match picture {
                    Some((name, (pw, ph))) => {
                        let _ = write!(out, "<w:p><w:pPr><w:pStyle w:val=\"Base\"/>{jc}</w:pPr><w:r>");
                        self.drawings += 1;
                        drawing(out, &name, self.drawings, pw, ph, alt.as_deref());
                        out.push_str("</w:r></w:p>");
                    }
                    None => empty_paragraph(out),
                }
            }
        }
    }

    /// A bookmark (an empty range) called `name`.
    fn bookmark(&mut self, name: &str) -> String {
        let id = self.bookmarks;
        self.bookmarks += 1;
        format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\"/><w:bookmarkEnd w:id=\"{id}\"/>", escape(name))
    }
}

impl<W: std::io::Write> crate::fill::PageSink for DocxStream<W> {
    fn page(&mut self, page: crate::print::PrintPage, fonts: &FontSet) -> crate::Result<()> {
        self.page_xml(&page.items, fonts);
        self.pages += 1;
        let buf = std::mem::take(&mut self.buf);
        let r = self.zip.write(buf.as_bytes()).map_err(io);
        self.buf = buf;
        r
    }
}

/// Exports a filled document to a Word document.
pub fn write_docx(doc: &crate::print::PrintDocument, fonts: &FontSet) -> crate::Result<Vec<u8>> {
    use crate::fill::PageSink;
    let mut sink = DocxStream::new(Vec::new(), &doc.name, doc.page_width, doc.page_height, doc.landscape)?;
    for page in &doc.pages {
        sink.page(page.clone(), fonts)?;
    }
    sink.finish()
}

pub(crate) fn twips(pt: f32) -> i32 {
    (pt * 20.0).round() as i32
}

pub(crate) fn hex(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

pub(crate) fn rel_id(name: &str) -> String {
    format!("rId_{}", name.replace('.', "_"))
}

pub(crate) fn border(out: &mut String, side: &str, pen: &Pen) {
    if pen.width <= 0.0 {
        let _ = write!(out, "<w:{side} w:val=\"nil\"/>");
        return;
    }
    let val = match pen.style {
        LineStyle::Solid => "single",
        LineStyle::Dashed => "dashed",
        LineStyle::Dotted => "dotted",
        LineStyle::Double => "double",
    };
    // Eighths of a point, as Word wants them (at least a quarter point).
    let size = ((pen.width * 8.0).round() as i32).clamp(2, 96);
    let _ = write!(out, "<w:{side} w:val=\"{val}\" w:sz=\"{size}\" w:space=\"0\" w:color=\"{}\"/>", hex(pen.color));
}

/// Background, borders, and for a text its padding, vertical alignment and direction.
fn cell_style(out: &mut String, style: &CellStyle, text: Option<&CellInfo>) {
    if let Some(b) = &style.boxed {
        if b.iter().any(|p| p.width > 0.0) {
            out.push_str("<w:tcBorders>");
            border(out, "top", &b[0]);
            border(out, "left", &b[1]);
            border(out, "bottom", &b[2]);
            border(out, "right", &b[3]);
            out.push_str("</w:tcBorders>");
        }
    }
    if let Some(back) = text.and_then(|t| t.back).or(style.back) {
        let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(back));
    }
    let Some(t) = text else { return };
    let p = t.boxed.padding;
    let _ = write!(
        out,
        "<w:tcMar><w:top w:w=\"{}\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"{}\" w:type=\"dxa\"/></w:tcMar>",
        twips(p.top),
        twips(p.left),
        twips(p.bottom),
        twips(p.right)
    );
    match t.rotation {
        Rotation::Left => out.push_str("<w:textDirection w:val=\"btLr\"/>"),
        Rotation::Right => out.push_str("<w:textDirection w:val=\"tbRl\"/>"),
        _ => {}
    }
    let v = match t.valign {
        VAlign::Middle => "center",
        VAlign::Bottom => "bottom",
        VAlign::Top => "top",
    };
    let _ = write!(out, "<w:vAlign w:val=\"{v}\"/>");
}

fn empty_paragraph(out: &mut String) {
    out.push_str("<w:p><w:pPr><w:pStyle w:val=\"EMPTY_CELL_STYLE\"/></w:pPr></w:p>");
}

/// Run properties. `complex`: the text has characters Word sets as complex script (Arabic,
/// Hebrew, Indic, Thai), which take their bold, italic and size from the `Cs` properties.
pub(crate) fn run_props(
    out: &mut String,
    font: &crate::model::FontSpec,
    color: Color,
    back: Option<Color>,
    script: crate::rich::Script,
    complex: bool,
) {
    let name = escape(&font.name);
    let _ = write!(out, "<w:rPr><w:rFonts w:ascii=\"{name}\" w:hAnsi=\"{name}\" w:eastAsia=\"{name}\" w:cs=\"{name}\"/>");
    if font.bold {
        out.push_str(if complex { "<w:b/><w:bCs/>" } else { "<w:b/>" });
    }
    if font.italic {
        out.push_str(if complex { "<w:i/><w:iCs/>" } else { "<w:i/>" });
    }
    if font.strike {
        out.push_str("<w:strike/>");
    }
    let _ = write!(out, "<w:color w:val=\"{}\"/>", hex(color));
    // ST_HpsMeasure, in half points (including the empty cell style).
    const MIN_HALF_POINTS: f32 = 2.0;
    const MAX_HALF_POINTS: f32 = 1638.0;
    let half_points = (font.size * 2.0).round().clamp(MIN_HALF_POINTS, MAX_HALF_POINTS) as i32;
    let _ = write!(out, "<w:sz w:val=\"{half_points}\"/>");
    if complex {
        let _ = write!(out, "<w:szCs w:val=\"{half_points}\"/>");
    }
    if font.underline {
        out.push_str("<w:u w:val=\"single\"/>");
    }
    if let Some(b) = back {
        let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(b));
    }
    match script {
        crate::rich::Script::Super => out.push_str("<w:vertAlign w:val=\"superscript\"/>"),
        crate::rich::Script::Sub => out.push_str("<w:vertAlign w:val=\"subscript\"/>"),
        crate::rich::Script::Normal => {}
    }
    out.push_str("</w:rPr>");
}

/// A piece of text as runs, line breaks as `<w:br/>`.
fn text_run(out: &mut String, text: &str, props: &str) {
    for (i, line) in text.split('\n').enumerate() {
        out.push_str("<w:r>");
        out.push_str(props);
        if i > 0 {
            out.push_str("<w:br/>");
        }
        if !line.is_empty() {
            let _ = write!(out, "<w:t xml:space=\"preserve\">{}</w:t>", escape(line));
        }
        out.push_str("</w:r>");
    }
}

fn l_tooltip(link: &Option<std::sync::Arc<crate::print::LinkInfo>>) -> Option<&str> {
    link.as_ref().and_then(|l| l.tooltip.as_deref())
}

/// The field code of a link, as JasperReports' DOCX exporter writes it.
pub(crate) fn hyperlink_field(target: &crate::print::LinkTarget, tooltip: Option<&str>) -> String {
    use crate::print::LinkTarget;
    let quote = |s: &str| s.replace('"', "\\\"");
    let mut code = match target {
        LinkTarget::Url(url) => format!(" HYPERLINK \"{}\"", quote(url)),
        LinkTarget::RemoteAnchor { file, anchor } => format!(" HYPERLINK \"{}#{}\"", quote(file), quote(anchor)),
        LinkTarget::RemotePage { file, page } => format!(" HYPERLINK \"{}#JR_PAGE_ANCHOR_0_{page}\"", quote(file)),
        LinkTarget::Anchor(a) => format!(" HYPERLINK \\l \"{}\"", crate::xlsx::excel_name(a)),
        LinkTarget::Page(p) => format!(" HYPERLINK \\l \"JR_PAGE_ANCHOR_0_{p}\""),
    };
    code.push_str(" \\t \"_self\"");
    if let Some(t) = tooltip {
        code.push_str(&format!(" \\o \"{}\"", quote(t)));
    }
    code.push(' ');
    code
}

/// The paragraph properties JasperReports' DOCX exporter writes for a text's paragraph settings
/// and line spacing (`DocxParagraphHelper`): tab stops, line spacing with the space before and
/// after, and indents, in twentieths of a point cut to whole ones (`LengthUtil.twip`). They are
/// written in the order the schema wants them, and a negative first line indent as a hanging
/// one (JasperReports writes `w:firstLine="-200"`, which Word reads the same). `rtl`: the
/// paragraph is right to left (`w:bidi`, which goes between them).
pub(crate) fn paragraph_props(out: &mut String, p: Option<&TextParagraph>, rtl: bool) {
    use crate::model::LineSpacing;
    let Some(p) = p else {
        if rtl {
            out.push_str("<w:bidi/>");
        }
        return;
    };
    let para = &p.paragraph;
    let twip = |v: f32| (v * 20.0) as i32;
    if !para.tab_stops.is_empty() {
        out.push_str("<w:tabs>");
        for stop in &para.tab_stops {
            let val = match stop.align {
                TabAlign::Left => "left",
                TabAlign::Center => "center",
                TabAlign::Right => "right",
            };
            let _ = write!(out, "<w:tab w:val=\"{val}\" w:pos=\"{}\"/>", twip(stop.position as f32));
        }
        out.push_str("</w:tabs>");
    }
    if rtl {
        out.push_str("<w:bidi/>");
    }
    let (rule, line) = match p.line_spacing {
        LineSpacing::Single => ("auto", 240),
        LineSpacing::OneAndHalf => ("auto", 360),
        LineSpacing::Double => ("auto", 480),
        LineSpacing::Proportional(k) => ("auto", (k * 240.0) as i32),
        LineSpacing::AtLeast(size) => ("atLeast", twip(size)),
        LineSpacing::Fixed(size) => ("exact", twip(size)),
    };
    if p.line_spacing != LineSpacing::Single || para.spacing_before != 0 || para.spacing_after != 0 {
        let _ = write!(
            out,
            "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"{line}\" w:lineRule=\"{rule}\"/>",
            twip(para.spacing_before.max(0) as f32),
            twip(para.spacing_after.max(0) as f32)
        );
    }
    if para.first_line_indent != 0 || para.left_indent != 0 || para.right_indent != 0 {
        out.push_str("<w:ind");
        if para.left_indent != 0 {
            let _ = write!(out, " w:left=\"{}\"", twip(para.left_indent as f32));
        }
        if para.right_indent != 0 {
            let _ = write!(out, " w:right=\"{}\"", twip(para.right_indent as f32));
        }
        if para.first_line_indent > 0 {
            let _ = write!(out, " w:firstLine=\"{}\"", twip(para.first_line_indent as f32));
        } else if para.first_line_indent < 0 {
            let _ = write!(out, " w:hanging=\"{}\"", twip(-para.first_line_indent as f32));
        }
        out.push_str("/>");
    }
}

fn text_paragraphs(out: &mut String, t: &CellInfo, para: Option<&TextParagraph>, bookmark: Option<&str>, field: Option<&str>) {
    // A right-to-left paragraph: Word reads left and right in it from its start, the right.
    let rtl = crate::shape::is_rtl(&t.text);
    let jc = match (t.halign, rtl) {
        (HAlign::Center, _) => Some("center"),
        (HAlign::Right, false) | (HAlign::Left, true) => Some("right"),
        (HAlign::Right, true) => Some("left"),
        (HAlign::Justified, _) => Some("both"),
        _ => None,
    };
    out.push_str("<w:p><w:pPr><w:pStyle w:val=\"Base\"/>");
    paragraph_props(out, para, rtl);
    if let Some(jc) = jc {
        let _ = write!(out, "<w:jc w:val=\"{jc}\"/>");
    }
    if let Some(crate::model::Tag::Heading(level @ 1..=6)) = t.tag {
        let _ = write!(out, "<w:outlineLvl w:val=\"{}\"/>", level - 1);
    }
    out.push_str("</w:pPr>");
    if let Some(b) = bookmark {
        out.push_str(b);
    }
    if let Some(code) = field {
        let _ = write!(
            out,
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\">{}</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
            escape(code)
        );
    }
    if t.runs.is_empty() {
        let mut props = String::new();
        let complex = crate::shape::needs_shaping(&t.text);
        run_props(&mut props, &t.font, t.color, None, crate::rich::Script::Normal, complex);
        text_run(out, &t.text, &props);
    } else {
        for run in &t.runs {
            let Some(piece) = t.text.get(run.start..run.end) else { continue };
            let mut props = String::new();
            let complex = crate::shape::needs_shaping(piece);
            run_props(&mut props, &run.style.font, run.style.color, run.style.back, run.style.script, complex);
            text_run(out, piece, &props);
        }
    }
    if field.is_some() {
        out.push_str("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
    }
    out.push_str("</w:p>");
}

/// The size an image is shown at in its cell (points).
pub(crate) fn fit(data: &ImageData, shape: &Shape, w: f32, h: f32) -> (f32, f32) {
    let (iw, ih) = match &data.pixels {
        Pixels::Svg(svg) => (svg.tree.size().width(), svg.tree.size().height()),
        _ => (data.width as f32, data.height as f32),
    };
    match shape {
        Shape::Image { scale: crate::model::ScaleImage::FillFrame, .. } => (w, h),
        Shape::Image { scale: crate::model::ScaleImage::Clip, .. } => (iw, ih),
        _ => {
            let k = if iw > 0.0 && ih > 0.0 { (w / iw).min(h / ih) } else { 1.0 };
            (iw * k, ih * k)
        }
    }
}

pub(crate) fn drawing(out: &mut String, name: &str, id: usize, w: f32, h: f32, alt: Option<&str>) {
    let descr = crate::ooxml::descr(alt);
    let (cx, cy) = (((w * 12700.0).round() as i64).max(1), ((h * 12700.0).round() as i64).max(1));
    let rid = rel_id(name);
    let _ = write!(
        out,
        "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\"{descr}/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"{name}\"{descr}/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"
    );
}

/// A native chart (number `n`, from 1, among the document's charts) placed in the text.
pub(crate) fn chart_drawing(out: &mut String, n: usize, id: usize, w: f32, h: f32, alt: Option<&str>) {
    let descr = crate::ooxml::descr(alt);
    let (cx, cy) = (((w * 12700.0).round() as i64).max(1), ((h * 12700.0).round() as i64).max(1));
    let chart = crate::ooxml::chart::chart_ref(&crate::ooxml::chart_rel_id(n));
    let _ = write!(
        out,
        "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/><wp:docPr id=\"{id}\" name=\"Chart {id}\"{descr}/><wp:cNvGraphicFramePr/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"{}\">{chart}</a:graphicData></a:graphic></wp:inline></w:drawing>",
        crate::ooxml::chart::CHART_NS
    );
}

pub(crate) const DOCUMENT_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\n <w:body>\n";

const STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\n <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"DejaVu Sans\" w:hAnsi=\"DejaVu Sans\" w:eastAsia=\"DejaVu Sans\" w:cs=\"DejaVu Sans\"/><w:sz w:val=\"20\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\n <w:style w:type=\"paragraph\" w:styleId=\"Base\" w:default=\"1\"><w:name w:val=\"Base\"/><w:qFormat/></w:style>\n <w:style w:type=\"paragraph\" w:styleId=\"EMPTY_CELL_STYLE\"><w:name w:val=\"EMPTY_CELL_STYLE\"/><w:basedOn w:val=\"Base\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr></w:style>\n</w:styles>\n";

const SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"800\"/><w:compat/></w:settings>\n";

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>\n";

#[cfg(test)]
mod tests {
    /// One table per page, a page break before each page after the first, the texts in
    /// their cells, late values ("page 2 of 5") included.
    #[test]
    fn writes_a_table_per_page() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/33-page-x-of-y");
        let template = std::fs::read_to_string(dir.join("report.jrxml")).unwrap();
        let rows: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("data.json")).unwrap()).unwrap();
        let mut renderer = crate::Renderer::new();
        let report = renderer.parse(&template).unwrap();
        let docx = renderer.render_report_json(&report, &rows, &serde_json::json!({}), crate::Format::Docx).unwrap();
        let records = crate::data::records_from_json(&report, &rows).unwrap();
        let stats = renderer
            .render_to(&report, Box::new(records.into_iter().map(Ok)), Default::default(), crate::Format::Pdf, Vec::new())
            .unwrap();
        let pages = stats.pages;
        let files = crate::zip::tests::read(&docx);
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        for part in ["word/document.xml", "word/styles.xml", "[Content_Types].xml", "_rels/.rels", "word/_rels/document.xml.rels"]
        {
            assert!(names.contains(&part), "{part}");
        }
        let xml = String::from_utf8(files.iter().find(|(n, _)| n == "word/document.xml").unwrap().1.clone()).unwrap();
        let tables = xml.matches("<w:tbl>").count();
        assert!(tables > 1);
        assert_eq!(xml.matches("w:type=\"page\"").count(), tables - 1);
        assert_eq!(tables, pages);
        // The total of "Page 1 of 5", known only at the end, is in the text.
        assert!(xml.contains(&format!("> {pages}</w:t>")), "late page totals are in the text");
    }

    /// Renders a template (with the rows of a fixture's data file, if any) to a Word document
    /// and returns its `document.xml` and `settings.xml`.
    fn render(template: &str, rows: serde_json::Value) -> (String, String) {
        let mut renderer = crate::Renderer::new();
        let report = renderer.parse(template).unwrap();
        let docx = renderer.render_report_json(&report, &rows, &serde_json::json!({}), crate::Format::Docx).unwrap();
        let files = crate::zip::tests::read(&docx);
        let part = |name: &str| String::from_utf8(files.iter().find(|(n, _)| n == name).unwrap().1.clone()).unwrap();
        (part("word/document.xml"), part("word/settings.xml"))
    }

    fn fixture(name: &str) -> (String, String) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
        let template = std::fs::read_to_string(dir.join("report.jrxml")).unwrap();
        let rows =
            std::fs::read_to_string(dir.join("data.json")).map_or(serde_json::json!([]), |t| serde_json::from_str(&t).unwrap());
        render(&template, rows)
    }

    /// Where the run whose text starts with `text` has its text.
    fn text_at(xml: &str, text: &str) -> usize {
        xml.find(&format!("<w:t xml:space=\"preserve\">{text}")).unwrap_or_else(|| panic!("{text}"))
    }

    /// The paragraph properties of the paragraph whose text starts with `text`.
    fn props<'a>(xml: &'a str, text: &str) -> &'a str {
        let at = text_at(xml, text);
        let start = xml[..at].rfind("<w:pPr>").unwrap();
        let end = start + xml[start..].find("</w:pPr>").unwrap();
        &xml[start + "<w:pPr>".len()..end]
    }

    /// Word takes the size, bold and italic of complex scripts from properties of their own
    /// (`w:szCs`, `w:bCs` and `w:iCs`; ECMA-376 Part 1, 17.3.2), and their font from `w:cs`:
    /// without them Thai text would show in the default size, neither bold nor italic. A run in
    /// another script does not have the three, though it is in the same element. Both layouts of
    /// the document write them.
    #[test]
    fn complex_scripts_have_properties_of_their_own() {
        let text = |y: u32, attributes: &str, text: &str| {
            format!(
                r#"<staticText><reportElement x="0" y="{y}" width="280" height="30"/><textElement {attributes}><font fontName="DejaVu Sans" size="14" isBold="true" isItalic="true"/></textElement><text><![CDATA[{text}]]></text></staticText>"#
            )
        };
        let body = [text(0, "", "ยอดรวม"), text(40, "", "Total"), text(80, r#"markup="styled""#, "Sales <u>ยอดขาย</u>")].concat();
        for flow in [false, true] {
            let template = format!(
                r#"<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="t" whenNoDataType="AllSectionsNoDetail" pageWidth="300" pageHeight="200" columnWidth="280" leftMargin="10" rightMargin="10" topMargin="10" bottomMargin="10"><property name="ferroreport.export.docx.flow" value="{flow}"/><title><band height="120">{body}</band></title></jasperReport>"#
            );
            let (xml, _) = render(&template, serde_json::json!([]));
            assert_eq!(xml.contains("<w:tbl>"), !flow, "the layout asked for");
            // The properties of the run whose text starts with `text`.
            let run = |text: &str| {
                let at = text_at(&xml, text);
                &xml[xml[..at].rfind("<w:rPr>").unwrap()..at]
            };
            for thai in ["ยอดรวม", "ยอดขาย"] {
                let run = run(thai);
                for property in
                    ["w:cs=\"DejaVu Sans\"", "<w:b/><w:bCs/>", "<w:i/><w:iCs/>", "<w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/>"]
                {
                    assert!(run.contains(property), "{thai}, flow {flow}: {property} in {run}");
                }
            }
            for latin in ["Total", "Sales "] {
                let run = run(latin);
                assert!(run.contains("<w:b/><w:i/>") && !run.contains("Cs"), "{latin}, flow {flow}: {run}");
            }
        }
    }

    /// Spacing before and after, line spacing, indents and tab stops, as JasperReports 6.20.6
    /// writes them for fixture 82 (unzipped and compared element by element): from the element,
    /// a style, a style it inherits from, a conditional style and style properties.
    #[test]
    fn writes_paragraph_spacing_like_jasperreports() {
        let (xml, settings) = fixture("82-paragraph-spacing");
        let spacing = |before: i32, after: i32, line: i32, rule: &str| {
            format!("<w:spacing w:before=\"{before}\" w:after=\"{after}\" w:line=\"{line}\" w:lineRule=\"{rule}\"/>")
        };
        assert_eq!(props(&xml, "Top and left"), format!("<w:pStyle w:val=\"Base\"/>{}", spacing(240, 160, 240, "auto")));
        assert_eq!(
            props(&xml, "Middle and centered"),
            format!("<w:pStyle w:val=\"Base\"/>{}<w:jc w:val=\"center\"/>", spacing(240, 160, 240, "auto"))
        );
        assert!(props(&xml, "Justified with one and a half").contains(&spacing(200, 200, 360, "auto")));
        assert!(props(&xml, "Fixed spacing of 14 points").contains(&spacing(120, 0, 280, "exact")));
        assert!(props(&xml, "From the style Spaced").contains(&spacing(200, 120, 312, "auto")));
        assert!(props(&xml, "MoreSpaced inherits").contains(&spacing(400, 120, 240, "auto")));
        assert!(props(&xml, "HTML paragraphs").contains(&spacing(140, 400, 240, "auto")));
        assert!(props(&xml, "A fixed style property").contains(&spacing(320, 600, 240, "auto")));
        assert_eq!(
            props(&xml, "Tab stops and indents"),
            format!(
                "<w:pStyle w:val=\"Base\"/><w:tabs><w:tab w:val=\"right\" w:pos=\"1800\"/></w:tabs>{}<w:ind w:left=\"100\" w:firstLine=\"300\"/>",
                spacing(220, 0, 240, "auto")
            )
        );
        // A conditional style that gives even rows space before; style properties from an
        // expression, none in the third row.
        assert_eq!(props(&xml, "Anchors: a conditional"), "<w:pStyle w:val=\"Base\"/>");
        assert!(props(&xml, "Bolts: a conditional").contains(&spacing(240, 0, 240, "auto")));
        assert!(props(&xml, "One line.").contains(&spacing(80, 500, 240, "auto")));
        assert_eq!(props(&xml, "A note long enough"), "<w:pStyle w:val=\"Base\"/>");
        assert!(settings.contains("<w:defaultTabStop w:val=\"800\"/>"), "JasperReports' tab stops every 40 points");
    }

    /// Every kind of line spacing, a negative first line indent, a right indent and centered
    /// tab stops, compared with what JasperReports 6.20.6 writes for the same template.
    #[test]
    fn writes_every_line_spacing_like_jasperreports() {
        let text = |x: i32, y: i32, paragraph: &str, text: &str| {
            format!(
                "<staticText><reportElement x=\"{x}\" y=\"{y}\" width=\"170\" height=\"80\"/><textElement>{paragraph}</textElement><text><![CDATA[{text}]]></text></staticText>"
            )
        };
        let template = format!(
            r#"<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="spacing-kinds" whenNoDataType="AllSectionsNoDetail" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
<style name="Base" isDefault="true" fontName="DejaVu Sans" fontSize="10"/><title><band height="200">{}{}{}{}{}{}</band></title></jasperReport>"#,
            text(0, 0, r#"<paragraph lineSpacing="Double" spacingAfter="3"/>"#, "Double spacing.\nSecond line."),
            text(
                190,
                0,
                r#"<paragraph lineSpacing="AtLeast" lineSpacingSize="16.5" rightIndent="12" leftIndent="7"/>"#,
                "At least 16.5.\nSecond line."
            ),
            text(
                380,
                0,
                r#"<paragraph lineSpacing="Proportional" lineSpacingSize="1.15" firstLineIndent="-10" leftIndent="20" tabStopWidth="25"><tabStop position="33" alignment="Center"/><tabStop position="75" alignment="Left"/></paragraph>"#,
                "Proportional 1.15\ttab\nSecond\tline."
            ),
            text(
                0,
                100,
                r#"<paragraph lineSpacing="Fixed" lineSpacingSize="12.3" spacingBefore="2"/>"#,
                "Fixed 12.3.\nSecond line."
            ),
            text(190, 100, r#"<paragraph lineSpacing="1_1_2"/>"#, "One and a half only.\nSecond line."),
            text(380, 100, "", "No settings.\nSecond line."),
        );
        let (xml, _) = render(&template, serde_json::json!([]));
        let base = "<w:pStyle w:val=\"Base\"/>";
        assert_eq!(
            props(&xml, "Double spacing."),
            format!("{base}<w:spacing w:before=\"0\" w:after=\"60\" w:line=\"480\" w:lineRule=\"auto\"/>")
        );
        assert_eq!(
            props(&xml, "At least 16.5."),
            format!("{base}<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"330\" w:lineRule=\"atLeast\"/><w:ind w:left=\"140\" w:right=\"240\"/>")
        );
        // JasperReports writes the negative first line indent as w:firstLine="-200"; Word wants
        // a hanging indent for it, which reads the same.
        assert_eq!(
            props(&xml, "Proportional 1.15"),
            format!("{base}<w:tabs><w:tab w:val=\"center\" w:pos=\"660\"/><w:tab w:val=\"left\" w:pos=\"1500\"/></w:tabs><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"276\" w:lineRule=\"auto\"/><w:ind w:left=\"400\" w:hanging=\"200\"/>")
        );
        assert_eq!(
            props(&xml, "Fixed 12.3."),
            format!("{base}<w:spacing w:before=\"40\" w:after=\"0\" w:line=\"246\" w:lineRule=\"exact\"/>")
        );
        assert_eq!(
            props(&xml, "One and a half only."),
            format!("{base}<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"360\" w:lineRule=\"auto\"/>")
        );
        assert_eq!(props(&xml, "No settings."), base);
    }
}
