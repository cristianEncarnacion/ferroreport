//! Native charts for Word, PowerPoint and Excel: the chart part (`c:chartSpace`), the workbook
//! with its data that Office opens to edit it, and the relationships and content types they need.
//!
//! @author Cristian Encarnacion

use crate::chart::native::{NativeChart, NativeKind, NativeSeries};
use crate::chart::Edge;
use crate::model::Color;
use crate::xlsx::escape;
use crate::zip::ZipStream;
use std::fmt::Write as _;

/// Namespace of chart parts.
pub(crate) const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
/// The relationship type from a document to a chart.
pub(crate) const CHART_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
/// The relationship type from a chart to its workbook.
const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package";
const CHART_TYPE: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const XLSX_TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
/// The sheet of the chart's workbook that holds its data.
const SHEET: &str = "Sheet1";
const AXIS_CATEGORY: u32 = 50_010;
const AXIS_VALUE: u32 = 50_020;
/// Default sizes (points) of the chart's text when the template says nothing.
const MIN_FONT: f32 = 6.0;

fn io(e: std::io::Error) -> crate::Error {
    crate::Error::Io(e.to_string())
}

fn hex(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

/// The column name of column `i` (from 0): A, B, ... Z, AA.
fn column(mut i: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (i % 26) as u8) as char);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    name
}

/// Where the parts of chart `n` (from 1) are, in a package whose main part lives in `dir`
/// (`word`, `ppt`, `xl`).
pub(crate) fn chart_path(dir: &str, n: impl std::fmt::Display) -> String {
    format!("{dir}/charts/chart{n}.xml")
}

/// Writes chart `n` (from 1) and what it needs under `dir`.
pub(crate) fn write_parts<W: std::io::Write>(
    zip: &mut ZipStream<W>,
    dir: &str,
    n: impl std::fmt::Display,
    c: &NativeChart,
) -> crate::Result<()> {
    zip.add(&chart_path(dir, &n), chart_xml(c, Data::Workbook).as_bytes()).map_err(io)?;
    let mut rels = String::from(super::RELATIONSHIPS_HEAD);
    super::relationship(&mut rels, "rId1", PACKAGE_REL, &format!("../embeddings/Microsoft_Excel_Sheet{n}.xlsx"), false);
    rels.push_str("\n</Relationships>\n");
    zip.add(&format!("{dir}/charts/_rels/chart{n}.xml.rels"), rels.as_bytes()).map_err(io)?;
    zip.add(&format!("{dir}/embeddings/Microsoft_Excel_Sheet{n}.xlsx"), &workbook(c)?).map_err(io)
}

/// The content types of `count` charts under `dir`, to put in `[Content_Types].xml` before its
/// closing tag, with the default for the workbooks.
pub(crate) fn content_types<'a>(paths: impl Iterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut any = false;
    for path in paths {
        any = true;
        let _ = write!(out, "<Override PartName=\"/{path}\" ContentType=\"{CHART_TYPE}\"/>");
    }
    if any {
        out.insert_str(0, &format!("<Default Extension=\"xlsx\" ContentType=\"{XLSX_TYPE}\"/>"));
    }
    out
}

/// A paragraph of a chart's title or axis title.
fn para(text: &str, size: f32, bold: bool, font: &str, color: Option<Color>) -> String {
    let fill = color.map(fill).unwrap_or_default();
    format!(
        "<a:p><a:pPr><a:defRPr sz=\"{sz}\" b=\"{b}\">{fill}<a:latin typeface=\"{f}\"/></a:defRPr></a:pPr><a:r><a:rPr lang=\"es-DO\" sz=\"{sz}\" b=\"{b}\">{fill}<a:latin typeface=\"{f}\"/></a:rPr><a:t>{t}</a:t></a:r></a:p>",
        sz = (size.max(MIN_FONT) * 100.0).round() as i32,
        b = bold as u8,
        f = escape(font),
        t = escape(text)
    )
}

/// A title made of `paragraphs` (from [`para`]).
fn title_of(paragraphs: &str) -> String {
    format!("<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/>{paragraphs}</c:rich></c:tx><c:overlay val=\"0\"/></c:title>")
}

/// The text properties of a part of the chart: its font and color.
fn tx_pr(size: f32, font: &str, color: Color) -> String {
    format!(
        "<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"{}\">{}<a:latin typeface=\"{}\"/></a:defRPr></a:pPr><a:endParaRPr lang=\"es-DO\"/></a:p></c:txPr>",
        (size.max(MIN_FONT) * 100.0).round() as i32,
        fill(color),
        escape(font)
    )
}

fn fill(color: Color) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(color))
}

fn str_cache(out: &mut String, values: &[&str]) {
    let _ = write!(out, "<c:strCache><c:ptCount val=\"{}\"/>", values.len());
    for (i, v) in values.iter().enumerate() {
        let _ = write!(out, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", escape(v));
    }
    out.push_str("</c:strCache>");
}

/// Where the data of a chart is: cells of the chart's own workbook (Word, PowerPoint), or the
/// chart itself (Excel, where a chart's cells are the host workbook's, not one embedded).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Data {
    Workbook,
    Literal,
}

fn series_xml(out: &mut String, c: &NativeChart, i: usize, s: &NativeSeries, data: Data) {
    let last = c.categories.len() + 1;
    let col = column(i + 1);
    let _ = write!(out, "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
    if data == Data::Literal {
        let _ = write!(out, "<c:tx><c:v>{}</c:v></c:tx>", escape(&s.name));
    } else {
        let _ = write!(out, "<c:tx><c:strRef><c:f>{SHEET}!${col}$1</c:f>");
        str_cache(out, &[&s.name]);
        out.push_str("</c:strRef></c:tx>");
    }
    match c.kind {
        NativeKind::Bar { .. } => {
            let _ = write!(out, "<c:spPr>{}</c:spPr><c:invertIfNegative val=\"0\"/>", fill(s.color));
        }
        NativeKind::Line => {
            if c.show_lines {
                let _ = write!(out, "<c:spPr><a:ln w=\"22225\" cap=\"rnd\">{}<a:round/></a:ln></c:spPr>", fill(s.color));
            } else {
                out.push_str("<c:spPr><a:ln w=\"22225\"><a:noFill/></a:ln></c:spPr>");
            }
            if c.show_shapes {
                let _ = write!(
                    out,
                    "<c:marker><c:symbol val=\"circle\"/><c:size val=\"5\"/><c:spPr>{f}<a:ln w=\"9525\">{f}</a:ln></c:spPr></c:marker>",
                    f = fill(s.color)
                );
            } else {
                out.push_str("<c:marker><c:symbol val=\"none\"/></c:marker>");
            }
        }
        NativeKind::Area { .. } => {
            let _ = write!(out, "<c:spPr>{}</c:spPr>", fill(s.color));
        }
        NativeKind::Pie => {
            out.push_str("<c:spPr><a:ln w=\"9525\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:ln></c:spPr>");
            for (p, color) in s.point_colors.iter().enumerate() {
                let _ = write!(
                    out,
                    "<c:dPt><c:idx val=\"{p}\"/><c:bubble3D val=\"0\"/><c:spPr>{}<a:ln w=\"9525\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:ln></c:spPr></c:dPt>",
                    fill(*color)
                );
            }
        }
    }
    // Only pie sections are labeled: the category charts draw no value labels.
    if c.show_labels && c.kind == NativeKind::Pie {
        // The picture labels each section with its name, as `PieSectionLabelGenerator` does.
        out.push_str("<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"1\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/><c:showLeaderLines val=\"1\"/></c:dLbls>");
    }
    let cats: Vec<&str> = c.categories.iter().map(String::as_str).collect();
    let format = c.number_format.as_deref().unwrap_or("General");
    let linked = data == Data::Workbook;
    if linked {
        let _ = write!(out, "<c:cat><c:strRef><c:f>{SHEET}!$A$2:$A${last}</c:f>");
        str_cache(out, &cats);
        out.push_str("</c:strRef></c:cat>");
        let _ = write!(out, "<c:val><c:numRef><c:f>{SHEET}!${col}$2:${col}${last}</c:f><c:numCache>");
    } else {
        out.push_str("<c:cat><c:strLit>");
        let _ = write!(out, "<c:ptCount val=\"{}\"/>", cats.len());
        for (p, v) in cats.iter().enumerate() {
            let _ = write!(out, "<c:pt idx=\"{p}\"><c:v>{}</c:v></c:pt>", escape(v));
        }
        out.push_str("</c:strLit></c:cat><c:val><c:numLit>");
    }
    let _ = write!(out, "<c:formatCode>{}</c:formatCode><c:ptCount val=\"{}\"/>", escape(format), s.values.len());
    for (p, v) in s.values.iter().enumerate() {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            let _ = write!(out, "<c:pt idx=\"{p}\"><c:v>{v}</c:v></c:pt>");
        }
    }
    out.push_str(if linked { "</c:numCache></c:numRef></c:val>" } else { "</c:numLit></c:val>" });
    if c.kind == NativeKind::Line {
        out.push_str("<c:smooth val=\"0\"/>");
    }
    out.push_str("</c:ser>");
}

/// The part of a chart (`c:chartSpace`).
pub(crate) fn chart_xml(c: &NativeChart, data: Data) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    let _ = write!(
        out,
        "<c:chartSpace xmlns:c=\"{CHART_NS}\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:date1904 val=\"0\"/><c:roundedCorners val=\"0\"/><c:chart>"
    );
    match c.title.as_deref() {
        Some(t) => {
            let mut paras = para(t, c.title_size, c.title_bold, &c.font_name, Some(c.title_color));
            if let Some(sub) = &c.subtitle {
                paras.push_str(&para(sub, c.subtitle_size, false, &c.font_name, Some(c.subtitle_color)));
            }
            out.push_str(&title_of(&paras));
            out.push_str("<c:autoTitleDeleted val=\"0\"/>");
        }
        None => out.push_str("<c:autoTitleDeleted val=\"1\"/>"),
    }
    out.push_str("<c:plotArea><c:layout/>");
    let (horizontal, stacked) = match c.kind {
        NativeKind::Bar { horizontal, stacked } => (horizontal, stacked),
        NativeKind::Area { stacked } => (false, stacked),
        _ => (false, false),
    };
    let group = |stacked: bool| if stacked { "stacked" } else { "standard" };
    let axes = format!("<c:axId val=\"{AXIS_CATEGORY}\"/><c:axId val=\"{AXIS_VALUE}\"/>");
    match c.kind {
        NativeKind::Bar { .. } => {
            let _ = write!(
                out,
                "<c:barChart><c:barDir val=\"{}\"/><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>",
                if horizontal { "bar" } else { "col" },
                if stacked { "stacked" } else { "clustered" }
            );
            for (i, s) in c.series.iter().enumerate() {
                series_xml(&mut out, c, i, s, data);
            }
            let _ = write!(
                out,
                "<c:gapWidth val=\"150\"/>{}{axes}</c:barChart>",
                if stacked { "<c:overlap val=\"100\"/>" } else { "" }
            );
        }
        NativeKind::Line => {
            out.push_str("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>");
            for (i, s) in c.series.iter().enumerate() {
                series_xml(&mut out, c, i, s, data);
            }
            let _ = write!(out, "<c:marker val=\"1\"/>{axes}</c:lineChart>");
        }
        NativeKind::Area { .. } => {
            let _ = write!(out, "<c:areaChart><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>", group(stacked));
            for (i, s) in c.series.iter().enumerate() {
                series_xml(&mut out, c, i, s, data);
            }
            let _ = write!(out, "{axes}</c:areaChart>");
        }
        NativeKind::Pie => {
            out.push_str("<c:pieChart><c:varyColors val=\"1\"/>");
            for (i, s) in c.series.iter().enumerate() {
                series_xml(&mut out, c, i, s, data);
            }
            out.push_str("<c:firstSliceAng val=\"0\"/></c:pieChart>");
        }
    }
    if c.kind != NativeKind::Pie {
        let (cat_pos, val_pos) = if horizontal { ("l", "b") } else { ("b", "l") };
        // Bars lie down starting from the top (as JFreeChart draws them): the first category
        // goes first from the top, and the value axis stays at the bottom.
        let (orientation, crosses) = if horizontal { ("maxMin", "max") } else { ("minMax", "autoZero") };
        let format = c.number_format.as_deref().unwrap_or("General");
        let _ = write!(
            out,
            "<c:catAx><c:axId val=\"{AXIS_CATEGORY}\"/><c:scaling><c:orientation val=\"{orientation}\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{cat_pos}\"/>"
        );
        if let Some(t) = &c.category_title {
            out.push_str(&title_of(&para(t, c.font_size, false, &c.font_name, None)));
        }
        let _ = write!(
            out,
            "<c:numFmt formatCode=\"General\" sourceLinked=\"0\"/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{AXIS_VALUE}\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>"
        );
        let _ = write!(out, "<c:valAx><c:axId val=\"{AXIS_VALUE}\"/><c:scaling><c:orientation val=\"minMax\"/>");
        if let Some(v) = c.value_max.filter(|v| v.is_finite()) {
            let _ = write!(out, "<c:max val=\"{v}\"/>");
        }
        if let Some(v) = c.value_min.filter(|v| v.is_finite()) {
            let _ = write!(out, "<c:min val=\"{v}\"/>");
        }
        let _ = write!(
            out,
            "</c:scaling><c:delete val=\"0\"/><c:axPos val=\"{val_pos}\"/><c:majorGridlines><c:spPr><a:ln w=\"6350\"><a:solidFill><a:srgbClr val=\"C0C0C0\"/></a:solidFill></a:ln></c:spPr></c:majorGridlines>"
        );
        if let Some(t) = &c.value_title {
            out.push_str(&title_of(&para(t, c.font_size, false, &c.font_name, None)));
        }
        let _ = write!(
            out,
            "<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{AXIS_CATEGORY}\"/><c:crosses val=\"{crosses}\"/><c:crossBetween val=\"{}\"/></c:valAx>",
            escape(format),
            if matches!(c.kind, NativeKind::Area { .. }) { "midCat" } else { "between" }
        );
    }
    if let Some(back) = c.plot_back {
        let _ = write!(out, "<c:spPr>{}</c:spPr>", fill(back));
    }
    out.push_str("</c:plotArea>");
    if let Some(edge) = c.legend {
        let pos = match edge {
            Edge::Top => "t",
            Edge::Bottom => "b",
            Edge::Left => "l",
            Edge::Right => "r",
        };
        let _ = write!(
            out,
            "<c:legend><c:legendPos val=\"{pos}\"/><c:overlay val=\"0\"/>{}</c:legend>",
            tx_pr(c.font_size, &c.font_name, c.legend_color)
        );
    }
    out.push_str("<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>");
    // A chart with no background of its own is transparent, as its picture is.
    let back = c.back.map(fill).unwrap_or_else(|| "<a:noFill/>".to_string());
    let _ = write!(
        out,
        "<c:spPr>{back}<a:ln><a:noFill/></a:ln></c:spPr>{}",
        tx_pr(c.font_size, &c.font_name, Color { r: 0, g: 0, b: 0 })
    );
    if data == Data::Workbook {
        out.push_str("<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData>");
    }
    out.push_str("</c:chartSpace>\n");
    out
}

/// The workbook with the chart's data (categories down the first column, one series per column)
/// that Office opens when someone edits the chart's data.
pub(crate) fn workbook(c: &NativeChart) -> crate::Result<Vec<u8>> {
    let mut sheet = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>",
    );
    sheet.push_str("<row r=\"1\">");
    for (i, s) in c.series.iter().enumerate() {
        let _ = write!(sheet, "<c r=\"{}1\" t=\"inlineStr\"><is><t>{}</t></is></c>", column(i + 1), escape(&s.name));
    }
    sheet.push_str("</row>");
    for (r, cat) in c.categories.iter().enumerate() {
        let row = r + 2;
        let _ = write!(sheet, "<row r=\"{row}\"><c r=\"A{row}\" t=\"inlineStr\"><is><t>{}</t></is></c>", escape(cat));
        for (i, s) in c.series.iter().enumerate() {
            if let Some(v) = s.values.get(r).copied().flatten().filter(|v| v.is_finite()) {
                let _ = write!(sheet, "<c r=\"{}{row}\"><v>{v}</v></c>", column(i + 1));
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>\n");
    let mut zip = ZipStream::new(Vec::new());
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    zip.add(
        "[Content_Types].xml",
        format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>\n").as_bytes(),
    )
    .map_err(io)?;
    let mut root = String::from(super::RELATIONSHIPS_HEAD);
    super::relationship(
        &mut root,
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "xl/workbook.xml",
        false,
    );
    root.push_str("\n</Relationships>\n");
    zip.add("_rels/.rels", root.as_bytes()).map_err(io)?;
    zip.add(
        "xl/workbook.xml",
        format!("{head}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"{SHEET}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>\n").as_bytes(),
    )
    .map_err(io)?;
    let mut rels = String::from(super::RELATIONSHIPS_HEAD);
    super::relationship(
        &mut rels,
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet",
        "worksheets/sheet1.xml",
        false,
    );
    rels.push_str("\n</Relationships>\n");
    zip.add("xl/_rels/workbook.xml.rels", rels.as_bytes()).map_err(io)?;
    zip.add("xl/worksheets/sheet1.xml", sheet.as_bytes()).map_err(io)?;
    zip.finish().map_err(io)
}

/// The `c:chart` element that places a chart in a drawing (`rid` is its relationship).
pub(crate) fn chart_ref(rid: &str) -> String {
    format!(
        "<c:chart xmlns:c=\"{CHART_NS}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"{}\"/>",
        escape(rid)
    )
}

/// A chart's part for Excel: its data inside the chart, with no embedded workbook.
pub(crate) fn write_literal<W: std::io::Write>(
    zip: &mut ZipStream<W>,
    dir: &str,
    n: impl std::fmt::Display,
    c: &NativeChart,
) -> crate::Result<()> {
    zip.add(&chart_path(dir, n), chart_xml(c, Data::Literal).as_bytes()).map_err(io)
}
