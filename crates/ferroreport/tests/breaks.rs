//! Where bands end before the page does, as JasperReports 6.20.6 prints them (fixtures 103 to
//! 109, compared with it pixel by pixel by `tools/compare.py`): `<break>` elements, table footers
//! on a page of their own, subreports that start with room for their headers only, and the page
//! that the space under a subreport takes.
//!
//! @author Cristian Encarnacion

use ferroreport::print::{PrintDocument, PrintItem};
use ferroreport::Renderer;
use std::path::PathBuf;

/// The lines of text of some items: baseline, left edge and text.
fn lines(items: &[PrintItem], out: &mut Vec<(f32, f32, String)>) {
    for item in items {
        match item {
            PrintItem::Text(t) => out.extend(t.lines.iter().map(|l| (l.baseline, l.x, l.text.clone()))),
            PrintItem::Cell(_, inner) => lines(std::slice::from_ref(inner), out),
            PrintItem::Group(inner) => lines(inner, out),
            _ => {}
        }
    }
}

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name)
}

fn fill(name: &str, template: &str, data: &serde_json::Value) -> PrintDocument {
    let mut renderer = Renderer::new().resource_dir(dir(name));
    let report = renderer.parse(template).unwrap();
    let records = ferroreport::data::records_from_json(&report, data).unwrap();
    renderer.fill(&report, &records, Default::default()).unwrap()
}

fn read(name: &str) -> (String, serde_json::Value) {
    let template = std::fs::read_to_string(dir(name).join("report.jrxml")).unwrap();
    let data = std::fs::read_to_string(dir(name).join("data.json")).unwrap();
    (template, serde_json::from_str(&data).unwrap())
}

/// The text of a page, from the top down.
fn text(doc: &PrintDocument, page: usize) -> String {
    let mut all = Vec::new();
    lines(&doc.pages[page - 1].items, &mut all);
    all.sort_by(|a, b| a.0.round().total_cmp(&b.0.round()).then(a.1.total_cmp(&b.1)));
    all.iter().map(|l| l.2.trim()).collect::<Vec<_>>().join(" ")
}

/// Checks what some pages of a fixture print, and how many it has.
fn check(name: &str, pages: usize, expected: &[(usize, &str)]) {
    let (template, data) = read(name);
    let doc = fill(name, &template, &data);
    for (page, words) in expected {
        assert_eq!(text(&doc, *page), *words, "page {page} of {name}");
    }
    assert_eq!(doc.pages.len(), pages, "{name}");
}

#[test]
fn a_break_puts_the_rest_of_the_band_on_the_next_page() {
    let expected = [
        (1, "title"),
        (2, "title, next page"),
        (3, "page header 3 column header case middle row 1 above beside column footer, 2 rows page footer, 2 rows"),
        (4, "page header 4 column header below row 3 column footer, 1 rows page footer, 1 rows"),
        (5, "page header 5 column header case twice row 4 first column footer, 2 rows page footer, 2 rows"),
        (6, "page header 6 column header second column footer, 0 rows page footer, null rows"),
        (7, "page header 7 column header third row 6 column footer, 1 rows page footer, 1 rows"),
        (9, "page header 9 column header floats fixed row 9 column footer, 1 rows page footer, 1 rows"),
        (10, "page header 10 column header case frame row 10 before in the frame after the frame column footer, 2 rows page footer, 2 rows"),
        (11, "page header 11 column header still in it row 12 column footer, 1 rows page footer, 1 rows"),
        (12, "page header 12 column header case top row 13 column footer, 2 rows page footer, 2 rows"),
        (22, "page header 22 column header together row 30 column footer, 1 rows page footer, 1 rows"),
        (23, "page header 23 column header case prevent row 31 column footer, 1 rows page footer, 1 rows"),
        (26, "page header 26 column header case again row 34 printed again column footer, 2 rows page footer, 2 rows"),
        (28, "page header 28 column header case tall row 37 beside a box column footer, 2 rows page footer, 2 rows"),
        (31, "page header 31 column header case group bands group header column footer, 0 rows page footer, null rows"),
        (32, "page header 32 column header its other half row 42 row 43 group footer column footer, 2 rows page footer, 2 rows"),
        (33, "page header 33 column header after 2 rows column footer, 0 rows page footer, null rows"),
        (35, "summary"),
        (36, "summary, next page"),
        (37, "summary, its end"),
    ];
    check("103-band-breaks", 37, &expected);
}

#[test]
fn a_column_break_goes_to_the_next_column_and_a_page_break_ends_them_all() {
    let expected = [
        (1, "page header 1 column 1 column 2 column break next column row 1 row 3 above column footer, 2 rows column footer, 1 rows page footer, 3 rows"),
        (3, "page header 3 column 1 column 2 next column above row 9 row 10 column footer, 2 rows column footer, 1 rows page footer, 3 rows"),
        (5, "page header 5 column 1 page break row 13 above column footer, 2 rows page footer, 2 rows"),
        (9, "page header 9 column 1 column 2 page break above column break above row 24 row 26 column footer, 2 rows column footer, 2 rows page footer, 4 rows"),
        (14, "page header 14 column 1 two column footer, 0 rows page footer, 0 rows"),
        (16, "page header 16 column 1 page break first above column footer, 1 rows page footer, 1 rows"),
        (18, "page header 18 column 1 column 2 group bands its other half group header row 40 group footer column footer, 0 rows column footer, 1 rows page footer, 1 rows"),
    ];
    check("104-column-breaks", 21, &expected);
}

#[test]
fn across_the_columns_what_is_under_a_break_is_not_printed() {
    let expected = [
        (1, "page header 1 column 1 column 2 column break row 1 above row 3 column footer, 3 rows column footer, 3 rows page footer, 3 rows"),
        (4, "page header 4 column 1 column 2 page break row 13 above row 15 row 16 row 17 row 18 column footer, 6 rows column footer, 6 rows page footer, 6 rows"),
        (8, "page header 8 column 1 column 2 both row 34 one column footer, 2 rows column footer, 2 rows page footer, 2 rows"),
        (9, "page header 9 column 1 column 2 row 36 column footer, 1 rows column footer, 1 rows page footer, 1 rows"),
    ];
    check("105-horizontal-breaks", 15, &expected);
}

#[test]
fn a_break_in_a_subreport_breaks_the_page_it_is_on() {
    let expected = [
        (1, "page header 1 with every band subreport title sub page header 1 sub column header sub row 1 sub above sub column footer 2 sub page footer 2 page footer"),
        (2, "page header 2 sub page header 2 sub column header sub below sub row 3 sub column footer 1 sub page footer 1 below it page footer"),
        (4, "page header 4 sub page header 2 sub column header under a break sub column footer 1 sub page footer 1 page footer"),
        (5, "page header 5 sub page header 3 sub column header under a break sub row 4 ends in a break sub column footer 2 sub page footer 2 page footer"),
        (8, "page header 8 below it page footer"),
        (9, "page header 9 top of the page bare row 2 page footer"),
        (11, "page header 11 its other half below it page footer"),
        (16, "page header 16 sub page header 2 sub column header sub below sub column footer 0 sub page footer 0 outer row 2 subreport title sub page header 1 sub column header sub row 1 sub column footer 1 sub page footer 1 page footer"),
        (17, "page header 17 sub page header 2 sub column header sub above sub column footer 1 sub page footer 1 page footer"),
        (18, "page header 18 sub page header 3 sub column header sub below sub column footer 0 sub page footer 0 below it page footer"),
    ];
    check("106-subreport-breaks", 18, &expected);
}

#[test]
fn a_table_footer_that_does_not_fit_goes_alone_on_the_next_page() {
    let expected = [
        (4, "page header 4 table footer rows 10 below it page footer"),
        (16, "page header 16 both footers, 9 rows column header n row 1 1 row 2 3 row 3 6 row 4 10 row 5 15 row 6 21 row 7 28 row 8 36 row 9 45 column footer on page 45 page footer"),
        (17, "page header 17 table footer rows 9 below it page footer"),
        (19, "page header 19 column header n column footer on page 55 table footer rows 10 below it page footer"),
        (32, "page header 32 column header n column footer on page null table footer rows 10 below it page footer"),
        (40, "page header 40 table footer rows 7 below it page footer"),
    ];
    check("107-table-footer-alone", 49, &expected);
}

#[test]
fn a_subreport_with_no_room_for_a_row_prints_its_headers_and_footers_there() {
    let expected = [
        (2, "page header 2 sub page header 2 sub column header sub row 1 sub row 2 sub column footer 2 sub page footer 2 below it page footer"),
        (5, "page header 5 room for 36 one sub page header 1 sub page footer 0 page footer"),
        (6, "page header 6 sub page header 2 sub column header sub row 1 sub row 2 sub column footer 2 sub page footer 2 below it page footer"),
        (7, "page header 7 room for 48 one sub page header 1 sub column header sub column footer 0 sub page footer 0 page footer"),
        (8, "page header 8 sub page header 2 sub column header sub row 1 sub row 2 sub column footer 2 sub page footer 2 below it page footer"),
        (11, "page header 11 room for 12 titled sub title page footer"),
        (12, "page header 12 sub page header 2 sub column header sub row 1 sub row 2 sub summary sub column footer 2 sub page footer 2 below it page footer"),
    ];
    check("108-subreport-headers-only", 61, &expected);
}

#[test]
fn space_under_a_subreport_past_the_page_leaves_an_empty_page() {
    let expected = [
        (4, "page header 4 sub page header 2 sub column header sub row 8 sub column footer 1 sub page footer 1 page footer"),
        (6, "page header 6 page footer"),
        (10, "page header 10 page footer"),
    ];
    check("109-subreport-exact-bottom", 12, &expected);
}

#[test]
fn a_row_that_no_page_has_room_for_does_not_go_on_for_ever() {
    // The page leaves the table room for its column header and footer and two points more, on
    // every page: the row prints all the same.
    let (template, data) = read("108-subreport-headers-only");
    let template = template.replace("pageHeight=\"200\"", "pageHeight=\"70\"").replace("$F{room} ==", "-$F{room} ==");
    let rows: Vec<_> = data.as_array().unwrap().iter().filter(|r| r["kind"] == "table").take(1).cloned().collect();
    let doc = fill("108-subreport-headers-only", &template, &serde_json::Value::Array(rows));
    let all: Vec<String> = (1..=doc.pages.len()).map(|p| text(&doc, p)).collect();
    assert!(doc.pages.len() < 10 && all.iter().any(|t| t.contains("row 2")), "{all:?}");
}

#[test]
fn a_report_without_pages_ignores_its_breaks() {
    let (template, data) = read("103-band-breaks");
    let template = template.replacen("<jasperReport ", "<jasperReport isIgnorePagination=\"true\" ", 1);
    let template = template.replace("isStartNewPage=\"true\"", "");
    let out = Renderer::new().render_document_json(&template, &data, &serde_json::json!({}), ferroreport::Format::Csv).unwrap();
    let csv = String::from_utf8(out.bytes).unwrap();
    let at = |t: &str| csv.find(t).unwrap_or_else(|| panic!("no {t:?} in {csv}"));
    assert!(at("title") < at("title, next page") && at("summary, next page") < at("summary, its end"));
    assert_eq!(csv.matches("page header").count(), 1);
}
