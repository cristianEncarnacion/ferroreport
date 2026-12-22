//! PowerPoint export (PPTX), laid out like JasperReports' `JRPptxExporter`: each page of the
//! report is a slide of the report's page size, and each element is a shape where it is on the
//! page.
//!
//! Texts are text boxes with their fonts, sizes, styles, colors, alignment, padding,
//! background and rotation; rectangles, ellipses and lines are shapes; images, charts and
//! barcodes are pictures; frames are rectangles under their elements. A box whose borders are
//! the same on every side is the shape's outline; other borders are drawn as lines (JasperReports
//! leaves them out). Links lead to web pages, other files, and the slides of this document that
//! hold their page or anchor. Slides and pictures are written as the pages are filled.

use crate::fonts::FontSet;
use crate::grid::{self, Node, What};
use crate::model::{BoxStyle, Color, HAlign, LineStyle, Pen, Rotation, VAlign};
use crate::office::{OfficeSettings, PptxTheme, THEME_COLORS};
use crate::ooxml::{self, Media};
use crate::print::{CellInfo, LinkInfo, LinkTarget, PrintItem, Shape};
use crate::xlsx::escape;
use crate::zip::ZipStream;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

pub(crate) const MIMETYPE: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

/// Pixels per point of the pictures drawn for charts and barcodes.
const PICTURE_SCALE: f32 = 2.0;

/// English Metric Units in a point.
const EMU: f32 = 12700.0;

/// The smallest and largest slide PowerPoint accepts (1 and 56 inches).
const MIN_SLIDE: i64 = 914_400;
const MAX_SLIDE: i64 = 51_206_400;

const SLIDE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
const HYPERLINK_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const LAYOUT_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
const NOTES_SLIDE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide";
const NOTES_MASTER_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster";
const THEME_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
const TABLE_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/table";
/// The size of the notes pages (7.5 by 10 inches, as PowerPoint makes them).
const NOTES_WIDTH: i64 = 6_858_000;
const NOTES_HEIGHT: i64 = 9_144_000;

fn io(e: std::io::Error) -> crate::Error {
    crate::Error::Io(e.to_string())
}

fn emu(pt: f32) -> i64 {
    (pt * EMU).round() as i64
}

fn hex(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

/// Where a link of a slide leads, resolved when the document ends (an anchor may be on a later
/// page).
#[derive(PartialEq)]
enum Link {
    External(String),
    Slide(u32),
    Anchor(String),
}

/// The relationships of a slide beyond its layout: pictures and links, by identifier.
#[derive(Default)]
struct SlideRels {
    pictures: Vec<String>,
    /// The native charts of the slide (their numbers in the document, from 1).
    charts: Vec<usize>,
    links: Vec<Link>,
    /// The speaker notes of the slide, one paragraph each.
    notes: Vec<String>,
}

/// Writes a presentation slide by slide.
pub struct PptxStream<W: std::io::Write> {
    zip: ZipStream<W>,
    width: i64,
    height: i64,
    title: String,
    media: Media,
    /// The relationships of every slide written so far.
    slides: Vec<SlideRels>,
    /// The slide each anchor is on (from 1).
    anchors: HashMap<String, u32>,
    /// The links and anchors of the page being written, by the box of their element.
    links: HashMap<(i32, i32, i32, i32), Arc<LinkInfo>>,
    /// The line spacing of the page's texts that are not single-spaced, by text.
    spacing: HashMap<usize, u32>,
    /// The slide being written: its XML, its relationships and its next shape identifier.
    buf: String,
    rels: SlideRels,
    next_id: u32,
    has_title: bool,
    office: OfficeSettings,
    /// The texts of the page drawn elsewhere (in the notes, in a table), by address.
    taken: HashSet<usize>,
}

impl<W: std::io::Write> PptxStream<W> {
    pub fn new(out: W, title: &str, page_width: f32, page_height: f32) -> crate::Result<PptxStream<W>> {
        Ok(PptxStream {
            zip: ZipStream::new(out),
            width: emu(page_width).clamp(MIN_SLIDE, MAX_SLIDE),
            height: emu(page_height).clamp(MIN_SLIDE, MAX_SLIDE),
            title: title.to_string(),
            media: Media::default(),
            slides: Vec::new(),
            anchors: HashMap::new(),
            links: HashMap::new(),
            spacing: HashMap::new(),
            buf: String::new(),
            rels: SlideRels::default(),
            next_id: 2,
            has_title: false,
            office: OfficeSettings::default(),
            taken: HashSet::new(),
        })
    }

    /// What the template asks of PowerPoint: native tables, the theme of the slide master.
    pub fn office(mut self, office: &OfficeSettings) -> Self {
        self.office = office.clone();
        self
    }

    /// Ends the presentation and writes the rest of the package.
    pub fn finish(mut self) -> crate::Result<W> {
        let count = self.slides.len();
        for (i, slide) in self.slides.iter().enumerate() {
            let mut rels = String::from(ooxml::RELATIONSHIPS_HEAD);
            ooxml::relationship(&mut rels, "rIdLayout", LAYOUT_REL, "../slideLayouts/slideLayout1.xml", false);
            for &n in &slide.charts {
                ooxml::relationship(
                    &mut rels,
                    &ooxml::chart_rel_id(n),
                    ooxml::chart::CHART_REL,
                    &format!("../charts/chart{n}.xml"),
                    false,
                );
            }
            for name in &slide.pictures {
                ooxml::relationship(&mut rels, &picture_id(name), ooxml::IMAGE, &format!("../media/{name}"), false);
            }
            if !slide.notes.is_empty() {
                ooxml::relationship(
                    &mut rels,
                    "rIdNotes",
                    NOTES_SLIDE_REL,
                    &format!("../notesSlides/notesSlide{}.xml", i + 1),
                    false,
                );
            }
            for (n, link) in slide.links.iter().enumerate() {
                let id = format!("rIdLink{n}");
                // A link to a page or an anchor the document does not have stays on its slide.
                let here = i as u32 + 1;
                match link {
                    Link::External(target) => ooxml::relationship(&mut rels, &id, HYPERLINK_REL, target, true),
                    Link::Slide(p) => {
                        let p = if (1..=count as u32).contains(p) { *p } else { here };
                        ooxml::relationship(&mut rels, &id, SLIDE_REL, &format!("slide{p}.xml"), false)
                    }
                    Link::Anchor(a) => {
                        let p = self.anchors.get(a).copied().unwrap_or(here);
                        ooxml::relationship(&mut rels, &id, SLIDE_REL, &format!("slide{p}.xml"), false)
                    }
                }
            }
            rels.push_str("\n</Relationships>\n");
            self.zip.add(&format!("ppt/slides/_rels/slide{}.xml.rels", i + 1), rels.as_bytes()).map_err(io)?;
        }

        let noted: Vec<usize> = (0..count).filter(|&i| !self.slides[i].notes.is_empty()).collect();
        let mut pres = String::from(PRESENTATION_HEAD);
        if !noted.is_empty() {
            pres.push_str("<p:notesMasterIdLst><p:notesMasterId r:id=\"rIdNotesMaster\"/></p:notesMasterIdLst>");
        }
        if count > 0 {
            pres.push_str("<p:sldIdLst>");
            for i in 0..count {
                let _ = write!(pres, "<p:sldId id=\"{}\" r:id=\"rIdSlide{}\"/>", 256 + i, i + 1);
            }
            pres.push_str("</p:sldIdLst>");
        }
        let _ = writeln!(
            pres,
            "<p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"{NOTES_WIDTH}\" cy=\"{NOTES_HEIGHT}\"/>{}</p:presentation>",
            self.width,
            self.height,
            text_styles_default(&self.office.pptx_theme)
        );
        self.zip.add("ppt/presentation.xml", pres.as_bytes()).map_err(io)?;
        let mut rels = String::from(ooxml::RELATIONSHIPS_HEAD);
        ooxml::relationship(
            &mut rels,
            "rIdMaster",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster",
            "slideMasters/slideMaster1.xml",
            false,
        );
        ooxml::relationship(&mut rels, "rIdTheme", THEME_REL, "theme/theme1.xml", false);
        if !noted.is_empty() {
            ooxml::relationship(&mut rels, "rIdNotesMaster", NOTES_MASTER_REL, "notesMasters/notesMaster1.xml", false);
        }
        ooxml::relationship(
            &mut rels,
            "rIdTableStyles",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles",
            "tableStyles.xml",
            false,
        );
        for i in 1..=count {
            ooxml::relationship(&mut rels, &format!("rIdSlide{i}"), SLIDE_REL, &format!("slides/slide{i}.xml"), false);
        }
        rels.push_str("\n</Relationships>\n");
        self.zip.add("ppt/_rels/presentation.xml.rels", rels.as_bytes()).map_err(io)?;

        let theme = &self.office.pptx_theme;
        let master = SLIDE_MASTER
            .replace("{tree}", EMPTY_TREE)
            .replace("{background}", &hex(theme.background))
            .replace("{styles}", &master_text_styles());
        self.zip.add("ppt/slideMasters/slideMaster1.xml", master.as_bytes()).map_err(io)?;
        self.zip.add("ppt/slideMasters/_rels/slideMaster1.xml.rels", MASTER_RELS.as_bytes()).map_err(io)?;
        let layout = SLIDE_LAYOUT.replace("{tree}", EMPTY_TREE);
        self.zip.add("ppt/slideLayouts/slideLayout1.xml", layout.as_bytes()).map_err(io)?;
        self.zip.add("ppt/slideLayouts/_rels/slideLayout1.xml.rels", LAYOUT_RELS.as_bytes()).map_err(io)?;
        self.zip.add("ppt/theme/theme1.xml", theme_xml(theme).as_bytes()).map_err(io)?;
        if !noted.is_empty() {
            self.zip.add("ppt/theme/theme2.xml", theme_xml(theme).as_bytes()).map_err(io)?;
            self.zip.add("ppt/notesMasters/notesMaster1.xml", notes_master().as_bytes()).map_err(io)?;
            self.zip.add("ppt/notesMasters/_rels/notesMaster1.xml.rels", NOTES_MASTER_RELS.as_bytes()).map_err(io)?;
            for &i in &noted {
                let n = i + 1;
                self.zip
                    .add(&format!("ppt/notesSlides/notesSlide{n}.xml"), notes_slide(&self.slides[i].notes).as_bytes())
                    .map_err(io)?;
                let mut rels = String::from(ooxml::RELATIONSHIPS_HEAD);
                ooxml::relationship(&mut rels, "rIdNotesMaster", NOTES_MASTER_REL, "../notesMasters/notesMaster1.xml", false);
                ooxml::relationship(&mut rels, "rIdSlide", SLIDE_REL, &format!("../slides/slide{n}.xml"), false);
                rels.push_str("\n</Relationships>\n");
                self.zip.add(&format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"), rels.as_bytes()).map_err(io)?;
            }
        }
        self.zip.add("ppt/tableStyles.xml", TABLE_STYLES.as_bytes()).map_err(io)?;

        self.media.write_charts(&mut self.zip, "ppt")?;
        let mut types = String::from(CONTENT_TYPES_HEAD);
        types.push_str(&self.media.chart_types("ppt"));
        for i in 1..=count {
            let _ = write!(
                types,
                "<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"
            );
        }
        if !noted.is_empty() {
            types.push_str("<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/><Override PartName=\"/ppt/theme/theme2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>");
            for &i in &noted {
                let _ = write!(
                    types,
                    "<Override PartName=\"/ppt/notesSlides/notesSlide{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>",
                    i + 1
                );
            }
        }
        types.push_str("</Types>\n");
        self.zip.add("[Content_Types].xml", types.as_bytes()).map_err(io)?;
        self.zip.add("_rels/.rels", ooxml::root_rels("ppt/presentation.xml").as_bytes()).map_err(io)?;
        self.zip.add("docProps/core.xml", ooxml::core_xml(&self.title).as_bytes()).map_err(io)?;
        let app = APP.replace("{slides}", &count.to_string());
        self.zip.add("docProps/app.xml", app.as_bytes()).map_err(io)?;
        self.zip.finish().map_err(io)
    }

    fn slide_xml(&mut self, items: &[PrintItem], fonts: &FontSet) {
        let nodes = grid::nodes(items);
        let mut found = Vec::new();
        crate::xlsx::links(items, &mut found);
        let page = self.slides.len() as u32 + 1;
        for l in &found {
            if let Some(a) = &l.anchor {
                self.anchors.entry(a.clone()).or_insert(page);
            }
        }
        self.links = found.into_iter().map(|l| ((r(l.x), r(l.y), r(l.w), r(l.h)), l)).collect();
        // Texts are on the page itself or among the items of a frame that follow it.
        self.spacing.clear();
        for item in items {
            if let PrintItem::Cell(c, _) = item {
                if let Some(k) = line_spacing(item) {
                    self.spacing.insert(Arc::as_ptr(c) as usize, k);
                }
            }
        }
        self.next_id = 2;
        self.has_title = false;
        self.rels = SlideRels::default();
        self.taken.clear();
        // Texts for the notes, then the rows of texts that are tables, are not drawn as boxes.
        let mut texts = Vec::new();
        page_texts(&nodes, &mut texts);
        let mut shown = Vec::new();
        for t in texts {
            if t.hints.as_ref().is_some_and(|h| h.notes) {
                self.taken.insert(t as *const CellInfo as usize);
                self.rels.notes.extend(t.text.split('\n').map(|l| l.trim_end_matches('\r').to_string()));
            } else {
                shown.push(t);
            }
        }
        let tables: Vec<crate::office::TableRun<'_>> = if self.office.pptx_tables {
            crate::office::blocks(crate::office::lines(shown))
                .into_iter()
                .filter_map(|b| match b {
                    crate::office::Block::Table(t) => Some(t),
                    crate::office::Block::Line(_) => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        for table in &tables {
            for row in &table.rows {
                self.taken.extend(row.cells.iter().map(|c| *c as *const CellInfo as usize));
            }
        }
        let mut out = std::mem::take(&mut self.buf);
        out.clear();
        out.push_str(SLIDE_HEAD);
        out.push_str(TREE_HEAD);
        self.nodes(&mut out, &nodes, fonts);
        for table in &tables {
            self.table(&mut out, table);
        }
        out.push_str("</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>\n");
        self.buf = out;
    }

    fn nodes(&mut self, out: &mut String, nodes: &[Node<'_>], fonts: &FontSet) {
        for node in nodes {
            match &node.what {
                What::Text(t) => self.text(out, node, t),
                What::Shape(e, children, drawn) => {
                    let click = self.click(node);
                    let alt = ooxml::alt_of(e, drawn);
                    let area = [e.x, e.y, e.w, e.h];
                    match &e.shape {
                        // Its background, its elements, then its borders over them (as the PDF).
                        Shape::Frame => {
                            let boxed = e.boxed.unwrap_or(BoxStyle::plain(e.fore));
                            self.rectangle(out, "Frame", area, e.back, None, 0.0, click.as_deref());
                            self.nodes(out, children, fonts);
                            self.rectangle(out, "Frame", area, None, outline(&boxed), 0.0, None);
                            self.borders(out, area, &boxed);
                        }
                        Shape::Rectangle(pen) => {
                            let (fill, radius) = drawn
                                .iter()
                                .find_map(|i| match i {
                                    PrintItem::Rect { fill, radius, .. } => Some((*fill, *radius)),
                                    _ => None,
                                })
                                .unwrap_or((e.back, 0.0));
                            self.rectangle(out, "Rectangle", area, fill, *pen, radius, click.as_deref());
                        }
                        Shape::Ellipse(pen) => {
                            let fill = drawn
                                .iter()
                                .find_map(|i| match i {
                                    PrintItem::Ellipse { fill, .. } => Some(*fill),
                                    _ => None,
                                })
                                .unwrap_or(e.back);
                            let id = self.id();
                            shape_head(out, id, "Ellipse", click.as_deref(), false);
                            xfrm(out, area, 0, false, false);
                            out.push_str("<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>");
                            fill_and_line(out, fill, *pen);
                            out.push_str("</p:spPr>");
                            empty_body(out);
                            out.push_str("</p:sp>");
                        }
                        Shape::Line { pen, .. } => {
                            // Where the PDF draws it (thin lines along the middle of their box).
                            if let Some(PrintItem::Line { x1, y1, x2, y2, pen }) =
                                drawn.iter().find(|i| matches!(i, PrintItem::Line { .. }))
                            {
                                self.line(out, (*x1, *y1, *x2, *y2), pen, click.as_deref());
                            } else if pen.width > 0.0 {
                                self.line(out, (e.x, e.y, e.x + e.w, e.y + e.h), pen, click.as_deref());
                            }
                        }
                        Shape::Image { .. } => {
                            let boxed = e.boxed.unwrap_or(BoxStyle::plain(e.fore));
                            self.rectangle(out, "Image", area, e.back, None, 0.0, None);
                            if let Some(PrintItem::Image { x, y, w, h, clip, image }) =
                                drawn.iter().find(|i| matches!(i, PrintItem::Image { .. }))
                            {
                                if let Some(name) = self.media.image(image) {
                                    self.picture(out, &name, [*x, *y, *w, *h], *clip, click.as_deref(), alt.as_deref());
                                }
                            }
                            self.rectangle(out, "Image", area, None, outline(&boxed), 0.0, None);
                            self.borders(out, area, &boxed);
                        }
                        Shape::Picture { .. } => {
                            // A chart PowerPoint can draw is a native chart; a barcode, or a
                            // chart of another kind, is a picture of what the PDF draws there.
                            if e.w > 0.0 && e.h > 0.0 {
                                if let Some(chart) = ooxml::native_chart(e, drawn) {
                                    self.chart_frame(out, &chart, area, alt.as_deref(), click.as_deref());
                                } else if let Some(png) = crate::raster::render_png(drawn, fonts, area, PICTURE_SCALE) {
                                    let name = self.media.png(png);
                                    self.picture(out, &name, area, None, click.as_deref(), alt.as_deref());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// The `<a:hlinkClick>` of an element with a link.
    fn click(&mut self, node: &Node<'_>) -> Option<String> {
        let link = self.links.get(&(node.x, node.y, node.w, node.h))?.clone();
        let target = link.target.as_ref()?;
        let (to, jump) = match target {
            LinkTarget::Url(url) => (Link::External(url.clone()), false),
            LinkTarget::RemoteAnchor { file, anchor } => (Link::External(format!("{file}#{anchor}")), false),
            LinkTarget::RemotePage { file, page } => (Link::External(format!("{file}#JR_PAGE_ANCHOR_0_{page}")), false),
            LinkTarget::Page(p) => (Link::Slide(*p), true),
            LinkTarget::Anchor(a) => (Link::Anchor(a.clone()), true),
        };
        // Links of a slide that lead to the same place share their relationship.
        let n = match self.rels.links.iter().position(|l| *l == to) {
            Some(n) => n,
            None => {
                self.rels.links.push(to);
                self.rels.links.len() - 1
            }
        };
        let id = format!("rIdLink{n}");
        let mut s = format!("<a:hlinkClick r:id=\"{id}\"");
        if jump {
            s.push_str(" action=\"ppaction://hlinksldjump\"");
        }
        if let Some(t) = &link.tooltip {
            let _ = write!(s, " tooltip=\"{}\"", escape(t));
        }
        s.push_str("/>");
        Some(s)
    }

    #[allow(clippy::too_many_arguments)]
    fn rectangle(
        &mut self,
        out: &mut String,
        name: &str,
        area: [f32; 4],
        fill: Option<Color>,
        pen: Option<Pen>,
        radius: f32,
        click: Option<&str>,
    ) {
        if fill.is_none() && pen.is_none() && click.is_none() {
            return;
        }
        let id = self.id();
        shape_head(out, id, name, click, false);
        xfrm(out, area, 0, false, false);
        let short = area[2].min(area[3]);
        if radius > 0.0 && short > 0.0 {
            let adj = ((radius / short * 100_000.0).round() as i64).min(50_000);
            let _ = write!(
                out,
                "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>"
            );
        } else {
            out.push_str("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>");
        }
        fill_and_line(out, fill, pen);
        out.push_str("</p:spPr>");
        empty_body(out);
        out.push_str("</p:sp>");
    }

    /// The borders of a box that are not the same on every side, each as a line.
    fn borders(&mut self, out: &mut String, [x, y, w, h]: [f32; 4], boxed: &BoxStyle) {
        if outline(boxed).is_some() {
            return;
        }
        let sides = [
            (&boxed.top, (x, y, x + w, y)),
            (&boxed.left, (x, y, x, y + h)),
            (&boxed.bottom, (x, y + h, x + w, y + h)),
            (&boxed.right, (x + w, y, x + w, y + h)),
        ];
        for (pen, at) in sides {
            if pen.width > 0.0 {
                self.line(out, at, pen, None);
            }
        }
    }

    fn line(&mut self, out: &mut String, (x1, y1, x2, y2): (f32, f32, f32, f32), pen: &Pen, click: Option<&str>) {
        if pen.width <= 0.0 {
            return;
        }
        let id = self.id();
        let _ = write!(out, "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"Line {id}\">");
        if let Some(c) = click {
            out.push_str(c);
        }
        out.push_str("</p:cNvPr><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>");
        // A line from the bottom left to the top right is a box flipped vertically.
        let area = [x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs()];
        let flip_h = x2 < x1;
        let flip_v = (y2 < y1) != flip_h;
        xfrm(out, area, 0, flip_h && flip_v, flip_v && !flip_h);
        out.push_str("<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>");
        stroke(out, pen);
        out.push_str("</p:spPr></p:cxnSp>");
    }

    /// A native chart in `at` (x, y, w, h).
    fn chart_frame(
        &mut self,
        out: &mut String,
        chart: &crate::chart::native::NativeChart,
        at: [f32; 4],
        alt: Option<&str>,
        click: Option<&str>,
    ) {
        let n = self.media.chart(chart);
        self.rels.charts.push(n);
        let id = self.id();
        let descr = ooxml::descr(alt);
        let _ = write!(
            out,
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Chart {id}\"{descr}>{}</p:cNvPr><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>",
            click.unwrap_or("")
        );
        let _ = write!(
            out,
            "<p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm><a:graphic><a:graphicData uri=\"{}\">{}</a:graphicData></a:graphic></p:graphicFrame>",
            emu(at[0]),
            emu(at[1]),
            emu(at[2]).max(1),
            emu(at[3]).max(1),
            ooxml::chart::CHART_NS,
            ooxml::chart::chart_ref(&ooxml::chart_rel_id(n))
        );
    }

    /// A picture shown in `at` (x, y, w, h), cut to `clip`.
    #[allow(clippy::too_many_arguments)]
    fn picture(
        &mut self,
        out: &mut String,
        name: &str,
        at: [f32; 4],
        clip: Option<[f32; 4]>,
        click: Option<&str>,
        alt: Option<&str>,
    ) {
        let [x, y, w, h] = at;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        // What shows of the picture, and how much of it each side cuts (thousandths of a
        // percent of the picture).
        let (shown, cut) = match clip {
            Some([cx, cy, cw, ch]) => {
                let (l, t) = (x.max(cx), y.max(cy));
                let (r, b) = ((x + w).min(cx + cw), (y + h).min(cy + ch));
                if r <= l || b <= t {
                    return;
                }
                let k = |v: f32, size: f32| (v / size * 100_000.0).round() as i64;
                ([l, t, r - l, b - t], [k(l - x, w), k(t - y, h), k(x + w - r, w), k(y + h - b, h)])
            }
            None => (at, [0; 4]),
        };
        if !self.rels.pictures.iter().any(|n| n == name) {
            self.rels.pictures.push(name.to_string());
        }
        let id = self.id();
        let descr = ooxml::descr(alt);
        let _ = write!(out, "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\"{descr}>");
        if let Some(c) = click {
            out.push_str(c);
        }
        let _ = write!(
            out,
            "</p:cNvPr><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"{}\"/>",
            picture_id(name)
        );
        if cut != [0; 4] {
            let _ = write!(out, "<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>", cut[0], cut[1], cut[2], cut[3]);
        }
        out.push_str("<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>");
        xfrm(out, shown, 0, false, false);
        out.push_str("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>");
    }

    /// A native table of rows of texts.
    fn table(&mut self, out: &mut String, table: &crate::office::TableRun<'_>) {
        let widths = crate::office::column_widths(&table.columns);
        let heights: Vec<f32> = table
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| match table.rows.get(i + 1) {
                Some(next) => (next.top - row.top).max(row.bottom - row.top).max(1.0),
                None => (row.bottom - row.top).max(1.0),
            })
            .collect();
        let (x, y) = (table.columns[0].0, table.rows[0].top);
        let id = self.id();
        let _ = write!(
            out,
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm><a:graphic><a:graphicData uri=\"{TABLE_URI}\"><a:tbl><a:tblPr/><a:tblGrid>",
            emu(x),
            emu(y),
            widths.iter().map(|w| emu(*w)).sum::<i64>(),
            heights.iter().map(|h| emu(*h)).sum::<i64>()
        );
        for w in &widths {
            let _ = write!(out, "<a:gridCol w=\"{}\"/>", emu(*w));
        }
        out.push_str("</a:tblGrid>");
        for (row, h) in table.rows.iter().zip(&heights) {
            let _ = write!(out, "<a:tr h=\"{}\">", emu(*h));
            for t in &row.cells {
                out.push_str("<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>");
                let spacing = self.spacing.get(&(*t as *const CellInfo as usize)).copied();
                paragraphs(out, t, spacing);
                let p = t.boxed.padding;
                let anchor = match t.valign {
                    VAlign::Top => "t",
                    VAlign::Middle => "ctr",
                    VAlign::Bottom => "b",
                };
                let _ = write!(
                    out,
                    "</a:txBody><a:tcPr marL=\"{}\" marR=\"{}\" marT=\"{}\" marB=\"{}\" anchor=\"{anchor}\">",
                    emu(p.left),
                    emu(p.right),
                    emu(p.top),
                    emu(p.bottom)
                );
                for (tag, pen) in
                    [("a:lnL", &t.boxed.left), ("a:lnR", &t.boxed.right), ("a:lnT", &t.boxed.top), ("a:lnB", &t.boxed.bottom)]
                {
                    cell_line(out, tag, pen);
                }
                match t.back {
                    Some(c) => {
                        let _ = write!(out, "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(c));
                    }
                    None => out.push_str("<a:noFill/>"),
                }
                out.push_str("</a:tcPr></a:tc>");
            }
            out.push_str("</a:tr>");
        }
        out.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    }

    fn text(&mut self, out: &mut String, node: &Node<'_>, t: &CellInfo) {
        if self.taken.contains(&(t as *const CellInfo as usize)) {
            return;
        }
        let click = self.click(node);
        let id = self.id();
        let title = !self.has_title && t.tag == Some(crate::model::Tag::Heading(1));
        self.has_title |= title;
        shape_head(out, id, "Text", click.as_deref(), title);
        let area = [t.x, t.y, t.w, t.h];
        // A turned text box turns about its center: its unturned box is as wide as the
        // element is tall.
        let (rot, shape_area) = match t.rotation {
            Rotation::None => (0, area),
            Rotation::UpsideDown => (10_800_000, area),
            Rotation::Left | Rotation::Right => {
                let (cx, cy) = (t.x + t.w / 2.0, t.y + t.h / 2.0);
                let rot = if t.rotation == Rotation::Left { 16_200_000 } else { 5_400_000 };
                (rot, [cx - t.h / 2.0, cy - t.w / 2.0, t.h, t.w])
            }
        };
        xfrm(out, shape_area, rot, false, false);
        out.push_str("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>");
        fill_and_line(out, t.back, outline(&t.boxed));
        out.push_str("</p:spPr>");
        // The padding, on the sides of the turned box they end up on.
        let p = t.boxed.padding;
        let [l, top, rt, b] = match t.rotation {
            Rotation::None => [p.left, p.top, p.right, p.bottom],
            Rotation::Left => [p.bottom, p.left, p.top, p.right],
            Rotation::Right => [p.top, p.right, p.bottom, p.left],
            Rotation::UpsideDown => [p.right, p.bottom, p.left, p.top],
        };
        let anchor = match t.valign {
            VAlign::Top => "t",
            VAlign::Middle => "ctr",
            VAlign::Bottom => "b",
        };
        let _ = write!(
            out,
            "<p:txBody><a:bodyPr wrap=\"square\" lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\" rtlCol=\"0\" anchor=\"{anchor}\"><a:noAutofit/></a:bodyPr><a:lstStyle/>",
            emu(l),
            emu(top),
            emu(rt),
            emu(b)
        );
        let spacing = self.spacing.get(&(t as *const CellInfo as usize)).copied();
        paragraphs(out, t, spacing);
        out.push_str("</p:txBody></p:sp>");
        self.borders(out, area, &t.boxed);
    }
}

impl<W: std::io::Write> crate::fill::PageSink for PptxStream<W> {
    fn page(&mut self, page: crate::print::PrintPage, fonts: &FontSet) -> crate::Result<()> {
        self.slide_xml(&page.items, fonts);
        let n = self.slides.len() + 1;
        let buf = std::mem::take(&mut self.buf);
        let r = self.zip.add(&format!("ppt/slides/slide{n}.xml"), buf.as_bytes()).map_err(io);
        self.buf = buf;
        r?;
        for (name, bytes) in std::mem::take(&mut self.media.pending) {
            self.zip.add(&format!("ppt/media/{name}"), &bytes).map_err(io)?;
        }
        let rels = std::mem::take(&mut self.rels);
        self.slides.push(rels);
        Ok(())
    }
}

/// Exports a filled document to a PowerPoint presentation.
pub fn write_pptx(doc: &crate::print::PrintDocument, fonts: &FontSet) -> crate::Result<Vec<u8>> {
    use crate::fill::PageSink;
    let mut sink = PptxStream::new(Vec::new(), &doc.name, doc.page_width, doc.page_height)?;
    for page in &doc.pages {
        sink.page(page.clone(), fonts)?;
    }
    sink.finish()
}

fn r(v: f32) -> i32 {
    v.round() as i32
}

fn picture_id(name: &str) -> String {
    format!("rId_{}", name.replace('.', "_"))
}

/// The pen of a box whose four borders are the same (the shape's outline).
fn outline(b: &BoxStyle) -> Option<Pen> {
    (b.top.width > 0.0 && b.top == b.left && b.top == b.bottom && b.top == b.right).then_some(b.top)
}

fn shape_head(out: &mut String, id: u32, name: &str, click: Option<&str>, title: bool) {
    let _ = write!(out, "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\">");
    if let Some(c) = click {
        out.push_str(c);
    }
    out.push_str("</p:cNvPr><p:cNvSpPr/>");
    out.push_str(if title { "<p:nvPr><p:ph type=\"title\"/></p:nvPr>" } else { "<p:nvPr/>" });
    out.push_str("</p:nvSpPr><p:spPr>");
}

fn xfrm(out: &mut String, [x, y, w, h]: [f32; 4], rot: i64, flip_h: bool, flip_v: bool) {
    out.push_str("<a:xfrm");
    if rot != 0 {
        let _ = write!(out, " rot=\"{rot}\"");
    }
    if flip_h {
        out.push_str(" flipH=\"1\"");
    }
    if flip_v {
        out.push_str(" flipV=\"1\"");
    }
    let _ = write!(
        out,
        "><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        emu(x),
        emu(y),
        emu(w).max(0),
        emu(h).max(0)
    );
}

fn fill_and_line(out: &mut String, fill: Option<Color>, pen: Option<Pen>) {
    match fill {
        Some(c) => {
            let _ = write!(out, "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(c));
        }
        None => out.push_str("<a:noFill/>"),
    }
    match pen {
        Some(p) if p.width > 0.0 => stroke(out, &p),
        _ => out.push_str("<a:ln><a:noFill/></a:ln>"),
    }
}

fn stroke(out: &mut String, pen: &Pen) {
    let double = if pen.style == LineStyle::Double { " cmpd=\"dbl\"" } else { "" };
    let _ = write!(
        out,
        "<a:ln w=\"{}\"{double}><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
        emu(pen.width).max(1),
        hex(pen.color)
    );
    let dash = match pen.style {
        LineStyle::Dashed => "dash",
        LineStyle::Dotted => "sysDot",
        _ => "solid",
    };
    let _ = write!(out, "<a:prstDash val=\"{dash}\"/></a:ln>");
}

/// The body of a shape without text.
fn empty_body(out: &mut String) {
    out.push_str(
        "<p:txBody><a:bodyPr rtlCol=\"0\" anchor=\"ctr\"/><a:lstStyle/><a:p><a:endParaRPr dirty=\"0\"/></a:p></p:txBody>",
    );
}

// JasperReports' PowerPoint exporter maps just the two named multiples.
// The other modes, including fixed point sizes, use single spacing.
const SINGLE_PERCENT: u32 = 100_000;

fn line_spacing(item: &PrintItem) -> Option<u32> {
    use crate::model::LineSpacing;
    match crate::print::text_paragraph(item)?.line_spacing {
        LineSpacing::OneAndHalf => Some(SINGLE_PERCENT * 3 / 2),
        LineSpacing::Double => Some(SINGLE_PERCENT * 2),
        _ => None,
    }
}

/// The paragraphs of a text: one per line of its text, each with the runs of its styles.
fn paragraphs(out: &mut String, t: &CellInfo, spacing: Option<u32>) {
    let rtl = crate::shape::is_rtl(&t.text);
    let algn = match t.halign {
        HAlign::Left => "l",
        HAlign::Center => "ctr",
        HAlign::Right => "r",
        HAlign::Justified => "just",
    };
    let mut ppr = format!("<a:pPr algn=\"{algn}\"");
    if rtl {
        ppr.push_str(" rtl=\"1\"");
    }
    ppr.push('>');
    let pct = spacing.unwrap_or(SINGLE_PERCENT);
    let _ = write!(ppr, "<a:lnSpc><a:spcPct val=\"{pct}\"/></a:lnSpc><a:spcBef><a:spcPts val=\"0\"/></a:spcBef><a:spcAft><a:spcPts val=\"0\"/></a:spcAft></a:pPr>");
    // The styled pieces of the text.
    let plain = crate::rich::RunStyle { font: t.font.clone(), color: t.color, back: None, script: crate::rich::Script::Normal };
    let pieces: Vec<(&str, &crate::rich::RunStyle)> = if t.runs.is_empty() {
        vec![(t.text.as_str(), &plain)]
    } else {
        t.runs.iter().filter_map(|run| Some((t.text.get(run.start..run.end)?, &run.style))).collect()
    };
    out.push_str("<a:p>");
    out.push_str(&ppr);
    let mut last = &plain;
    for (piece, style) in pieces {
        for (i, line) in piece.split('\n').enumerate() {
            if i > 0 {
                end_paragraph(out, style);
                out.push_str("<a:p>");
                out.push_str(&ppr);
            }
            let line = line.trim_end_matches('\r');
            if !line.is_empty() {
                out.push_str("<a:r>");
                run_props(out, style, "a:rPr");
                let _ = write!(out, "<a:t>{}</a:t></a:r>", escape(line));
            }
        }
        last = style;
    }
    end_paragraph(out, last);
}

fn end_paragraph(out: &mut String, style: &crate::rich::RunStyle) {
    run_props(out, style, "a:endParaRPr");
    out.push_str("</a:p>");
}

fn run_props(out: &mut String, style: &crate::rich::RunStyle, tag: &str) {
    let font = &style.font;
    let size = ((font.size * 100.0).round() as i64).clamp(100, 400_000);
    let _ = write!(out, "<{tag} sz=\"{size}\" b=\"{}\" i=\"{}\"", font.bold as u8, font.italic as u8);
    if font.underline {
        out.push_str(" u=\"sng\"");
    }
    if font.strike {
        out.push_str(" strike=\"sngStrike\"");
    }
    match style.script {
        crate::rich::Script::Super => out.push_str(" baseline=\"30000\""),
        crate::rich::Script::Sub => out.push_str(" baseline=\"-25000\""),
        crate::rich::Script::Normal => {}
    }
    let _ = write!(out, " dirty=\"0\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(style.color));
    if let Some(b) = style.back {
        let _ = write!(out, "<a:highlight><a:srgbClr val=\"{}\"/></a:highlight>", hex(b));
    }
    let name = escape(&font.name);
    let _ = write!(out, "<a:latin typeface=\"{name}\"/><a:ea typeface=\"{name}\"/><a:cs typeface=\"{name}\"/></{tag}>");
}

/// The texts of a page, those in frames included.
fn page_texts<'a>(nodes: &[Node<'a>], out: &mut Vec<&'a CellInfo>) {
    for node in nodes {
        match &node.what {
            What::Text(t) => out.push(t),
            What::Shape(_, children, _) => page_texts(children, out),
        }
    }
}

/// A border of a table cell (`a:lnL`...): the pen, or none.
fn cell_line(out: &mut String, tag: &str, pen: &Pen) {
    if pen.width <= 0.0 {
        let _ = write!(out, "<{tag} w=\"0\"><a:noFill/></{tag}>");
        return;
    }
    let dash = match pen.style {
        LineStyle::Dashed => "dash",
        LineStyle::Dotted => "sysDot",
        _ => "solid",
    };
    let _ = write!(
        out,
        "<{tag} w=\"{}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:prstDash val=\"{dash}\"/></{tag}>",
        emu(pen.width).max(1),
        hex(pen.color)
    );
}

/// The theme of the slide master: its colors and fonts.
fn theme_xml(theme: &PptxTheme) -> String {
    let mut colors = String::new();
    for (name, color) in THEME_COLORS.iter().zip(&theme.colors) {
        let _ = write!(colors, "<a:{name}><a:srgbClr val=\"{}\"/></a:{name}>", hex(*color));
    }
    THEME
        .replace("{name}", &escape(&theme.name))
        .replace("{colors}", &colors)
        .replace("{major}", &escape(&theme.major_font))
        .replace("{minor}", &escape(&theme.minor_font))
}

/// The text styles of the master: titles in the theme's heading font, the rest in its body
/// font, in the theme's text color.
fn master_text_styles() -> String {
    let level = |font: &str, size: u32| {
        format!(
            "<a:lvl1pPr><a:defRPr sz=\"{size}\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"{font}\"/><a:ea typeface=\"{font}\"/><a:cs typeface=\"{font}\"/></a:defRPr></a:lvl1pPr>"
        )
    };
    format!(
        "<p:txStyles><p:titleStyle>{}</p:titleStyle><p:bodyStyle>{}</p:bodyStyle><p:otherStyle>{}</p:otherStyle></p:txStyles>",
        level("+mj-lt", 4400),
        level("+mn-lt", 2000),
        level("+mn-lt", 1800)
    )
}

/// The presentation's default text style: the theme's body font.
fn text_styles_default(_theme: &PptxTheme) -> String {
    String::from(
        "<p:defaultTextStyle><a:lvl1pPr><a:defRPr><a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/><a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl1pPr></p:defaultTextStyle>",
    )
}

/// The master of the notes pages: the picture of the slide above, the notes under it.
fn notes_master() -> String {
    let (w, h) = (NOTES_WIDTH, NOTES_HEIGHT);
    let (margin, image_h) = (w / 8, h * 3 / 8);
    format!(
        "{NOTES_HEAD}<p:notesMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{margin}\" y=\"{margin}\"/><a:ext cx=\"{}\" cy=\"{image_h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" sz=\"quarter\" idx=\"3\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{margin}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr vert=\"horz\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" rtlCol=\"0\"/><a:lstStyle/><a:p><a:endParaRPr lang=\"es-DO\"/></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:notesStyle><a:lvl1pPr marL=\"0\" algn=\"l\" rtl=\"0\"><a:defRPr sz=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/><a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl1pPr></p:notesStyle></p:notesMaster>\n",
        w - 2 * margin,
        margin * 2 + image_h,
        w - 2 * margin,
        h - margin * 3 - image_h
    )
}

/// The notes page of a slide: its picture and its notes, a paragraph per line.
fn notes_slide(notes: &[String]) -> String {
    let mut body = String::new();
    for line in notes {
        if line.is_empty() {
            body.push_str("<a:p><a:endParaRPr dirty=\"0\"/></a:p>");
        } else {
            let _ = write!(body, "<a:p><a:r><a:rPr dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>", escape(line));
        }
    }
    format!(
        "{NOTES_HEAD}<p:notes {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{body}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>\n"
    )
}

const NOTES_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

const NOTES_MASTER_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdTheme\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme2.xml\"/></Relationships>\n";

const PRESENTATION_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:presentation xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" saveSubsetFonts=\"1\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rIdMaster\"/></p:sldMasterIdLst>";

const SLIDE_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld>";

const TREE_HEAD: &str = "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>";

const EMPTY_TREE: &str = "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree>";

const SLIDE_MASTER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sldMaster xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{background}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>{tree}</p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rIdLayout\"/></p:sldLayoutIdLst>{styles}</p:sldMaster>\n";

const MASTER_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdLayout\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"rIdTheme\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/></Relationships>\n";

const SLIDE_LAYOUT: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sldLayout xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\">{tree}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>\n";

const LAYOUT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdMaster\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>\n";

/// A theme (a slide master needs one): its name, colors and fonts are filled in by [`theme_xml`].
const THEME: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"{name}\"><a:themeElements><a:clrScheme name=\"{name}\">{colors}</a:clrScheme><a:fontScheme name=\"{name}\"><a:majorFont><a:latin typeface=\"{major}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"{minor}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"{name}\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"12700\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"19050\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>\n";

const TABLE_STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a:tblStyleLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" def=\"{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}\"/>\n";

const CONTENT_TYPES_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/><Override PartName=\"/ppt/tableStyles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>";

const APP: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>ferroreport</Application><Slides>{slides}</Slides></Properties>\n";

#[cfg(test)]
mod tests {
    fn render(name: &str, rows: Option<serde_json::Value>) -> (Vec<(String, String)>, usize) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
        let read = |f: &str| std::fs::read_to_string(dir.join(f));
        // A report without data reads no rows.
        let rows =
            rows.unwrap_or_else(|| read("data.json").map(|t| serde_json::from_str(&t).unwrap()).unwrap_or(serde_json::json!([])));
        let params: serde_json::Value =
            read("params.json").map(|t| serde_json::from_str(&t).unwrap()).unwrap_or(serde_json::json!({}));
        let mut r = crate::Renderer::new().resource_dir(&dir);
        let report = r.parse(&read("report.jrxml").unwrap()).unwrap();
        let records = crate::data::records_from_json(&report, &rows).unwrap();
        let p = crate::params_from_json(&report, &params).unwrap();
        let mut pptx = Vec::new();
        let stats = r.render_to(&report, Box::new(records.into_iter().map(Ok)), p, crate::Format::Pptx, &mut pptx).unwrap();
        let parts =
            crate::zip::tests::read(&pptx).into_iter().map(|(n, d)| (n, String::from_utf8_lossy(&d).into_owned())).collect();
        (parts, stats.pages)
    }

    fn part<'a>(parts: &'a [(String, String)], name: &str) -> &'a str {
        parts.iter().find(|(n, _)| n == name).map(|(_, d)| d.as_str()).unwrap_or_else(|| panic!("{name}"))
    }

    /// Every part the package needs, and every relationship of a part leads to a part.
    fn check_package(parts: &[(String, String)], slides: usize) {
        for name in [
            "[Content_Types].xml",
            "_rels/.rels",
            "docProps/core.xml",
            "docProps/app.xml",
            "ppt/presentation.xml",
            "ppt/_rels/presentation.xml.rels",
            "ppt/slideMasters/slideMaster1.xml",
            "ppt/slideLayouts/slideLayout1.xml",
            "ppt/theme/theme1.xml",
        ] {
            part(parts, name);
        }
        let types = part(parts, "[Content_Types].xml");
        let pres = part(parts, "ppt/presentation.xml");
        assert_eq!(pres.matches("<p:sldId ").count(), slides);
        for i in 1..=slides {
            part(parts, &format!("ppt/slides/slide{i}.xml"));
            assert!(types.contains(&format!("PartName=\"/ppt/slides/slide{i}.xml\"")), "slide {i}");
        }
        assert!(!parts.iter().any(|(n, _)| n == &format!("ppt/slides/slide{}.xml", slides + 1)));
        for (name, rels) in parts.iter().filter(|(n, _)| n.ends_with(".rels")) {
            let dir = std::path::Path::new(name).parent().unwrap().parent().unwrap();
            for target in rels.split("Target=\"").skip(1).filter_map(|t| t.split('"').next()) {
                if rels.contains(&format!("Target=\"{target}\" TargetMode=\"External\"")) {
                    continue;
                }
                let mut path = dir.to_path_buf();
                for piece in target.split('/') {
                    match piece {
                        ".." => {
                            path.pop();
                        }
                        p => path.push(p),
                    }
                }
                let path = path.to_string_lossy().replace('\\', "/");
                assert!(parts.iter().any(|(n, _)| *n == path), "{name}: {target}");
            }
        }
    }

    /// A slide per page, of the page's size, with the texts as text boxes (late values like
    /// "page 2 of 5" included) and the shapes and lines of the report.
    #[test]
    fn writes_a_slide_per_page() {
        let (parts, pages) = render("33-page-x-of-y", None);
        assert!(pages > 1);
        check_package(&parts, pages);
        // A4 portrait (595 × 842 points) in EMU.
        assert!(part(&parts, "ppt/presentation.xml").contains("<p:sldSz cx=\"7556500\" cy=\"10693400\"/>"));
        let last = part(&parts, &format!("ppt/slides/slide{pages}.xml"));
        assert!(last.contains(&format!("<a:t>Page {pages} of</a:t>")));
        assert!(
            part(&parts, "ppt/slides/slide1.xml").contains(&format!("<a:t> {pages}</a:t>")),
            "late page totals are in the text"
        );

        let (parts, _) = render("02-invoice", None);
        let slide = part(&parts, "ppt/slides/slide1.xml");
        assert!(slide.contains("<a:t>Ferro Industrial SRL</a:t>"));
        assert!(slide.contains("sz=\"1800\" b=\"1\""), "18pt bold");
        assert!(slide.contains("<a:pPr algn=\"r\">"), "right aligned");
        assert!(slide.contains("<a:latin typeface=\"DejaVu Sans\"/>"));
        // The header's rounded rectangle and its outline.
        assert!(slide.contains("<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val 8571\"/>"));
        assert!(slide.contains("<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"C9D3DF\"/>"));

        let (parts, _) = render("08-styles-and-shapes", None);
        let slide = part(&parts, "ppt/slides/slide1.xml");
        assert!(slide.contains("prst=\"ellipse\""));
        assert!(slide.contains("<p:cxnSp>"));
        assert!(slide.contains("flipV=\"1\""), "a line going up");
        assert!(slide.contains("u=\"sng\"") && slide.contains("strike=\"sngStrike\"") && slide.contains("i=\"1\""));

        let (parts, _) = render("23-rotation", None);
        let slide = part(&parts, "ppt/slides/slide1.xml");
        for rot in ["16200000", "5400000", "10800000"] {
            assert!(slide.contains(&format!("<a:xfrm rot=\"{rot}\">")), "{rot}");
        }
    }

    #[test]
    fn a_report_without_pages_is_a_presentation_without_slides() {
        let (parts, pages) = render("02-invoice", Some(serde_json::json!([])));
        assert_eq!(pages, 0);
        check_package(&parts, 0);
        assert!(!part(&parts, "ppt/presentation.xml").contains("sldIdLst"));
    }

    /// Images, charts and barcodes are pictures, each image stored once.
    #[test]
    fn images_charts_and_barcodes_are_pictures() {
        let (parts, pages) = render("15-images", None);
        check_package(&parts, pages);
        let slide = part(&parts, "ppt/slides/slide1.xml");
        let rels = part(&parts, "ppt/slides/_rels/slide1.xml.rels");
        let media: Vec<&str> = parts.iter().map(|(n, _)| n.as_str()).filter(|n| n.starts_with("ppt/media/")).collect();
        // logo.png, photo.jpg, gray.png and the logo in the data (written once though used often).
        assert_eq!(media.len(), 4, "{media:?}");
        assert!(media.iter().any(|n| n.ends_with(".jpg")));
        for m in &media {
            let name = m.trim_start_matches("ppt/media/");
            assert!(rels.contains(&format!("Target=\"../media/{name}\"")), "{name}");
            assert!(slide.contains(&format!("r:embed=\"{}\"", super::picture_id(name))), "{name}");
        }
        assert!(slide.matches("<p:pic>").count() >= 9);
        // A clipped image shows the part of the picture that fits.
        assert!(slide.contains("<a:srcRect "));

        // Charts stay pictures unless the template asks for native ones (`chart_tests`).
        let (parts, _) = render("24-charts", None);
        assert!(part(&parts, "ppt/slides/slide2.xml").matches("<p:pic>").count() >= 6);
        let (parts, _) = render("18-barcodes", None);
        assert!(part(&parts, "ppt/slides/slide1.xml").matches("<p:pic>").count() >= 9);
    }

    /// Links to web pages and other files, and to the slides of pages and anchors of this
    /// document (an anchor may be on a later page).
    #[test]
    fn links_lead_to_pages_files_and_slides() {
        let (parts, pages) = render("46-links", None);
        check_package(&parts, pages);
        let slide = part(&parts, "ppt/slides/slide1.xml");
        let rels = part(&parts, "ppt/slides/_rels/slide1.xml.rels");
        assert!(rels.contains("Target=\"https://github.com/cristianEncarnacion/ferroreport\" TargetMode=\"External\""));
        assert!(rels.contains("Target=\"totals.pdf#Totals\" TargetMode=\"External\""));
        assert!(slide.contains("action=\"ppaction://hlinksldjump\""));
        // "Go to the Este region" and "Go to the Norte region" lead to the slides they start on.
        assert!(rels.contains("relationships/slide\" Target=\"slide2.xml\""));
        assert!(rels.contains("relationships/slide\" Target=\"slide3.xml\""));
    }
}
