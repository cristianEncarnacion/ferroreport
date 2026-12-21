//! Reports that ignore pagination (`isIgnorePagination="true"`, or the `IS_IGNORE_PAGINATION`
//! parameter): as in JasperReports, the report is one page as tall as its content, with the
//! page header and column header once at the top and the column and page footers once under
//! the last band.
//!
//! The report is filled on a page too tall to end ([`UNPAGED_HEIGHT`]); then the footers, which
//! the filler puts at the bottom of that page, are moved up under the content, and the page is
//! cut where the content ends.
//!
//! @author Cristian Encarnacion

use crate::model::Report;
use crate::print::{PrintDocument, PrintItem};
use crate::value::Value;
use std::collections::HashMap;

/// The height (points) of the page a report that ignores pagination is filled on: room for
/// about half a million rows of 15 points, with positions still exact to half a point.
pub const UNPAGED_HEIGHT: f32 = 8_000_000.0;

/// The parameter that asks for a report without pages, as in JasperReports.
pub const IGNORE_PAGINATION_PARAMETER: &str = "IS_IGNORE_PAGINATION";

/// What a value of `IS_IGNORE_PAGINATION` says, if it says anything.
fn flag(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Whether a report is filled without pages: the parameter, when given, else the template.
/// `default` is what applies when neither says (a flowing Word document asks for it).
pub(crate) fn ignores_pagination(report: &Report, params: &HashMap<String, Value>, default: bool) -> bool {
    match params.get(IGNORE_PAGINATION_PARAMETER).and_then(flag) {
        Some(b) => b,
        None => report.ignore_pagination || default,
    }
}

/// The report filled without pages: a copy whose page cannot end.
pub(crate) fn unpaged(report: &Report) -> Report {
    let mut r = report.clone();
    r.page_height = UNPAGED_HEIGHT;
    r
}

/// The top and bottom of what an item draws, when it is laid out on the page itself.
fn extent(item: &PrintItem) -> Option<(f32, f32)> {
    match item {
        PrintItem::Cell(info, _) => Some((info.y, info.y + info.h)),
        PrintItem::Element(info) => Some((info.y, info.y + info.h)),
        PrintItem::Link(info) => Some((info.y, info.y + info.h)),
        PrintItem::Chart(_) => None,
        PrintItem::Rect { y, h, .. } | PrintItem::Ellipse { y, h, .. } | PrintItem::Image { y, h, .. } => Some((*y, y + h)),
        PrintItem::Line { y1, y2, .. } => Some((y1.min(*y2), y1.max(*y2))),
        PrintItem::Shapes { y, .. } => Some((*y, *y)),
        PrintItem::Text(t) => {
            let top = t.lines.iter().map(|l| l.baseline - t.size).fold(f32::INFINITY, f32::min);
            let bottom = t.lines.iter().map(|l| l.baseline).fold(f32::NEG_INFINITY, f32::max);
            top.is_finite().then_some((top, bottom))
        }
        PrintItem::Group(items) | PrintItem::Paragraphs(_, items) => {
            let mut out: Option<(f32, f32)> = None;
            for (t, b) in items.iter().filter_map(extent) {
                out = Some(match out {
                    Some((t0, b0)) => (t0.min(t), b0.max(b)),
                    None => (t, b),
                });
            }
            out
        }
        PrintItem::Path { ops, .. } => {
            let ys = ops.iter().flat_map(|op| match *op {
                crate::print::PathOp::Move(_, y) | crate::print::PathOp::Line(_, y) => vec![y],
                crate::print::PathOp::Quad(_, a, _, b) => vec![a, b],
                crate::print::PathOp::Cubic(_, a, _, b, _, c) => vec![a, b, c],
                crate::print::PathOp::Close => vec![],
            });
            let (mut top, mut bottom) = (f64::INFINITY, f64::NEG_INFINITY);
            for y in ys {
                top = top.min(y);
                bottom = bottom.max(y);
            }
            top.is_finite().then_some((top as f32, bottom as f32))
        }
        PrintItem::Transform(..) => None,
    }
}

/// Items of a page that move together, and their extent (top, bottom).
type Owner = (std::ops::Range<usize>, Option<(f32, f32)>);

/// The items of a page with the extent each is moved by: an element marker and the items it
/// holds go together.
fn owners(items: &[PrintItem]) -> Vec<Owner> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let len = match &items[i] {
            PrintItem::Element(info) => info.len,
            _ => 0,
        };
        let end = (i + 1 + len).min(items.len());
        out.push((i..end, extent(&items[i])));
        i = end;
    }
    out
}

/// Moves the footers of a page filled without pages up under its content, and cuts the
/// document's pages where their content ends (with the bottom margin under it).
pub(crate) fn trim(doc: &mut PrintDocument, report: &Report) {
    const EPSILON: f32 = 0.5;
    let footer = report.page_footer.iter().chain(report.last_page_footer.iter()).map(|b| b.height).fold(0.0, f32::max)
        + report.column_footer.as_ref().map_or(0.0, |b| b.height);
    // The footers start at or below this line; everything else is above it.
    let zone = UNPAGED_HEIGHT - report.margins.bottom - footer - EPSILON;
    let mut height: f32 = 0.0;
    for page in &mut doc.pages {
        let groups = owners(&page.items);
        let content = groups
            .iter()
            .filter_map(|(_, e)| *e)
            .filter(|(top, _)| *top < zone)
            .map(|(_, bottom)| bottom)
            .fold(report.margins.top, f32::max);
        let footers_top = groups
            .iter()
            .filter_map(|(_, e)| *e)
            .filter(|(top, _)| *top >= zone)
            .map(|(top, _)| top)
            .fold(f32::INFINITY, f32::min);
        if footers_top.is_finite() {
            let dy = content - footers_top;
            for (range, e) in &groups {
                if e.is_some_and(|(top, _)| top >= zone) {
                    for item in &mut page.items[range.clone()] {
                        crate::fill::translate(item, 0.0, dy);
                    }
                }
            }
        }
        let bottom = page.items.iter().filter_map(extent).map(|(_, b)| b).fold(content, f32::max);
        height = height.max(bottom + report.margins.bottom);
    }
    doc.page_height = if doc.pages.is_empty() { report.margins.top + report.margins.bottom } else { height };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(params: serde_json::Value, format: crate::Format) -> (Vec<u8>, usize) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/33-page-x-of-y");
        let template = std::fs::read_to_string(dir.join("report.jrxml")).unwrap();
        let rows: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("data.json")).unwrap()).unwrap();
        let r = crate::Renderer::new().render_document_json(&template, &rows, &params, format).unwrap();
        (r.bytes, r.pages)
    }

    /// The parameter makes one page as tall as the content, with the page footer once, right
    /// under the last row.
    #[test]
    fn a_report_without_pages_is_one_page() {
        let (_, paged) = render(serde_json::json!({}), crate::Format::Pdf);
        assert!(paged > 1);
        let (pdf, pages) = render(serde_json::json!({ "IS_IGNORE_PAGINATION": true }), crate::Format::Pdf);
        assert_eq!(pages, 1);
        let text = String::from_utf8_lossy(&pdf);
        let media = text.split("/MediaBox [").nth(1).unwrap().split(']').next().unwrap().to_string();
        let height: f32 = media.split_whitespace().nth(3).unwrap().parse().unwrap();
        assert!(height > 842.0 && height < UNPAGED_HEIGHT / 100.0, "{media}");
        let (csv, _) = render(serde_json::json!({ "IS_IGNORE_PAGINATION": true }), crate::Format::Csv);
        let csv = String::from_utf8(csv).unwrap();
        assert_eq!(csv.matches("Page 1 of").count(), 1, "{csv}");
        let (xlsx, pages) = render(serde_json::json!({ "IS_IGNORE_PAGINATION": "true" }), crate::Format::Xlsx);
        assert_eq!(pages, 1);
        let parts = crate::zip::tests::read(&xlsx);
        let sheet = String::from_utf8_lossy(&parts.iter().find(|(n, _)| n == "xl/worksheets/sheet1.xml").unwrap().1).to_string();
        assert_eq!(sheet.matches("Page 1 of").count(), 1);
    }

    #[test]
    fn the_parameter_wins_over_the_template() {
        let mut report = crate::parse(
            "<jasperReport name=\"r\" isIgnorePagination=\"true\"><detail><band height=\"10\"/></detail></jasperReport>",
        )
        .unwrap();
        assert!(report.ignore_pagination);
        let mut params = HashMap::new();
        assert!(ignores_pagination(&report, &params, false));
        params.insert(IGNORE_PAGINATION_PARAMETER.to_string(), Value::Bool(false));
        assert!(!ignores_pagination(&report, &params, true));
        report.ignore_pagination = false;
        params.clear();
        assert!(ignores_pagination(&report, &params, true));
        assert!(!ignores_pagination(&report, &params, false));
    }
}
