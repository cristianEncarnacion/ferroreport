// @author Cristian Encarnacion
//! Native charts and alternative text in Word, PowerPoint and Excel, and the description of
//! charts in tagged PDFs. They exercise the real ZIP streams, without an Office installation.
use super::structure::validate;
use crate::{Format, Renderer};
use serde_json::{json, Value};
use std::collections::HashMap;

type Parts = HashMap<String, String>;

/// A report with one chart of `kind` over (region, quarter, sales) rows.
/// The report property that asks for native charts.
const NATIVE: &str = "  property ferroreport.export.charts.native true\n";

fn template(kind: &str, attrs: &str, plot: &str) -> String {
    build(true, kind, attrs, plot)
}

fn build(native: bool, kind: &str, attrs: &str, plot: &str) -> String {
    let native = if native { NATIVE } else { "" };
    format!(
        "report charts margins=20 pageWidth=595 pageHeight=842\n{native}  field region String\n  field quarter String\n  field sales Double\n  summary 300\n    chart 0,0 400x250 chartType={kind} evaluationTime=Report {attrs}\n      dataset kind=category\n        series\n          seriesExpression : $F{{region}}\n          categoryExpression : $F{{quarter}}\n          valueExpression : $F{{sales}}\n      plot {plot}\n"
    )
}

fn pie_template(attrs: &str) -> String {
    let native = NATIVE;
    format!(
        "report pie margins=20 pageWidth=595 pageHeight=842\n{native}  field region String\n  field sales Double\n  summary 300\n    chart 0,0 300x250 chartType=pie evaluationTime=Report {attrs}\n      dataset kind=pie\n        series\n          keyExpression : $F{{region}}\n          valueExpression : $F{{sales}}\n      plot\n"
    )
}

fn rows() -> Value {
    json!([
        {"region": "Norte", "quarter": "T1", "sales": 10.5},
        {"region": "Norte", "quarter": "T2", "sales": 12.0},
        {"region": "Sur", "quarter": "T1", "sales": 7.25},
        {"region": "Sur", "quarter": "T2", "sales": 9.0},
    ])
}

fn render(source: &str, format: Format) -> (Vec<u8>, Parts) {
    render_in(Renderer::new(), source, format)
}

fn render_in(mut renderer: Renderer, source: &str, format: Format) -> (Vec<u8>, Parts) {
    let bytes = renderer.render_json_as(source, &rows(), &json!({}), format).unwrap();
    if format == Format::Pdf {
        return (bytes, Parts::new());
    }
    let parts = crate::zip::tests::read(&bytes)
        .into_iter()
        .map(|(name, body)| (name, String::from_utf8_lossy(&body).into_owned()))
        .collect();
    (bytes, parts)
}

fn names(parts: &Parts) -> Vec<&str> {
    let mut v: Vec<&str> = parts.keys().map(String::as_str).collect();
    v.sort_unstable();
    v
}

const BAR: &str = "bar";

#[test]
fn word_writes_a_native_bar_chart_with_its_data_and_description() {
    let source = template(BAR, "title=\"Ventas por región\" alt=\"Ventas de cada región por trimestre\"", "");
    for flow in [false, true] {
        let mut renderer = Renderer::new().docx_flow(flow);
        let bytes = renderer.render_json_as(&source, &rows(), &json!({}), Format::Docx).unwrap();
        assert_eq!(validate(&bytes), Vec::<String>::new(), "flow={flow}");
        let parts: Parts = crate::zip::tests::read(&bytes)
            .into_iter()
            .map(|(n, b)| (n, String::from_utf8_lossy(&b).into_owned()))
            .collect();
        let doc = &parts["word/document.xml"];
        assert!(doc.contains("drawingml/2006/chart"), "flow={flow}: {doc}");
        assert!(doc.contains("descr=\"Ventas de cada región por trimestre\""), "flow={flow}: {doc}");
        assert!(!names(&parts).iter().any(|n| n.starts_with("word/media/")), "no picture when the chart is native");
        let chart = &parts["word/charts/chart1.xml"];
        assert!(chart.contains("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>"));
        assert_eq!(chart.matches("<c:ser>").count(), 2, "{chart}");
        assert!(chart.contains("<c:v>Norte</c:v>") && chart.contains("<c:v>Sur</c:v>"));
        assert!(chart.contains("<c:v>T1</c:v>") && chart.contains("<c:v>10.5</c:v>") && chart.contains("<c:v>7.25</c:v>"));
        assert!(chart.contains("<a:t>Ventas por región</a:t>"));
        assert!(chart.contains("<c:externalData r:id=\"rId1\">"));
        assert!(parts["word/charts/_rels/chart1.xml.rels"].contains("../embeddings/Microsoft_Excel_Sheet1.xlsx"));
        assert!(parts["word/_rels/document.xml.rels"].contains("charts/chart1.xml"));
        let types = &parts["[Content_Types].xml"];
        assert!(types.contains("PartName=\"/word/charts/chart1.xml\""));
        assert!(types.contains("Extension=\"xlsx\""));
        // The workbook that Office opens to edit the data holds the same numbers.
        let sheet = crate::zip::tests::read(&bytes)
            .into_iter()
            .find(|(n, _)| n == "word/embeddings/Microsoft_Excel_Sheet1.xlsx")
            .map(|(_, b)| b)
            .expect("embedded workbook");
        let inner: Parts = crate::zip::tests::read(&sheet)
            .into_iter()
            .map(|(n, b)| (n, String::from_utf8_lossy(&b).into_owned()))
            .collect();
        let data = &inner["xl/worksheets/sheet1.xml"];
        assert!(data.contains("<t>Norte</t>") && data.contains("<t>T2</t>") && data.contains("<v>12</v>"), "{data}");
    }
}

#[test]
fn powerpoint_and_excel_write_native_charts_too() {
    let source = template("stackedBar", "title=\"Apiladas\"", "orientation=Horizontal");
    let (bytes, parts) = render(&source, Format::Pptx);
    assert_eq!(validate(&bytes), Vec::<String>::new());
    let slide = &parts["ppt/slides/slide1.xml"];
    assert!(slide.contains("<p:graphicFrame>") && slide.contains("drawingml/2006/chart"), "{slide}");
    assert!(slide.contains("descr=\"Apiladas\""), "the title describes the chart: {slide}");
    assert!(parts["ppt/slides/_rels/slide1.xml.rels"].contains("../charts/chart1.xml"));
    let chart = &parts["ppt/charts/chart1.xml"];
    assert!(chart.contains("<c:barDir val=\"bar\"/><c:grouping val=\"stacked\"/>") && chart.contains("<c:overlap val=\"100\"/>"));
    assert!(parts["[Content_Types].xml"].contains("PartName=\"/ppt/charts/chart1.xml\""));

    let (bytes, parts) = render(&source, Format::Xlsx);
    assert_eq!(validate(&bytes), Vec::<String>::new());
    let drawing = &parts["xl/drawings/drawing1.xml"];
    assert!(drawing.contains("<xdr:graphicFrame") && drawing.contains("descr=\"Apiladas\""), "{drawing}");
    assert!(parts["xl/drawings/_rels/drawing1.xml.rels"].contains("../charts/chart1_1.xml"));
    assert!(parts["xl/charts/chart1_1.xml"].contains("<c:grouping val=\"stacked\"/>"));
    assert!(parts["[Content_Types].xml"].contains("PartName=\"/xl/charts/chart1_1.xml\""));
    // Excel reads a chart's cells from the workbook itself, so the data goes inside the chart.
    assert!(!parts.keys().any(|n| n.starts_with("xl/embeddings/")));
    assert!(parts["xl/charts/chart1_1.xml"].contains("<c:numLit>") && !parts["xl/charts/chart1_1.xml"].contains("externalData"));
}

#[test]
fn line_area_and_pie_charts_are_native() {
    for (kind, tag) in [("line", "<c:lineChart>"), ("area", "<c:areaChart>"), ("stackedArea", "<c:areaChart>")] {
        let (bytes, parts) = render(&template(kind, "", ""), Format::Docx);
        assert_eq!(validate(&bytes), Vec::<String>::new(), "{kind}");
        let chart = &parts["word/charts/chart1.xml"];
        assert!(chart.contains(tag), "{kind}: {chart}");
        assert!(chart.contains("<c:catAx>") && chart.contains("<c:valAx>"), "{kind}");
    }
    let (bytes, parts) = render(&pie_template("showLegend=false"), Format::Docx);
    assert_eq!(validate(&bytes), Vec::<String>::new());
    let chart = &parts["word/charts/chart1.xml"];
    assert!(chart.contains("<c:pieChart><c:varyColors val=\"1\"/>") && !chart.contains("<c:catAx>"), "{chart}");
    assert_eq!(chart.matches("<c:dPt>").count(), 2, "a color for each section: {chart}");
    assert!(!chart.contains("<c:legend>"));
}

#[test]
fn charts_that_office_cannot_draw_stay_pictures() {
    let source = "report xy margins=20 pageWidth=595 pageHeight=842\n  property ferroreport.export.charts.native true\n  field x Double\n  field y Double\n  summary 300\n    chart 0,0 300x250 chartType=scatter evaluationTime=Report\n      dataset kind=xy\n        series\n          xValueExpression : $F{x}\n          yValueExpression : $F{y}\n      plot\n";
    let data = json!([{"x": 1.0, "y": 2.0}, {"x": 2.0, "y": 4.0}]);
    let bytes = Renderer::new().render_json_as(source, &data, &json!({}), Format::Docx).unwrap();
    let parts = names_of(&bytes);
    assert!(parts.iter().any(|n| n.starts_with("word/media/") && n.ends_with(".png")), "{parts:?}");
    assert!(!parts.iter().any(|n| n.starts_with("word/charts/")));
}

fn names_of(bytes: &[u8]) -> Vec<String> {
    crate::zip::tests::read(bytes).into_iter().map(|(n, _)| n).collect()
}

#[test]
fn images_carry_their_description_in_every_format() {
    // A red pixel in a folder of its own, found as a resource.
    let dir = std::env::temp_dir().join("ferroreport-chart-tests-logo");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("logo.png"), crate::xlsx::encode_png(1, 1, &[255, 0, 0], false, None).unwrap()).unwrap();
    let source = "report logo margins=20 pageWidth=595 pageHeight=842\n  summary 100\n    image 0,0 50x50 alt=\"Logo de Ñandú & Cía\"\n      imageExpression : \"logo.png\"\n";
    for (format, part) in [
        (Format::Docx, "word/document.xml"),
        (Format::Pptx, "ppt/slides/slide1.xml"),
        (Format::Xlsx, "xl/drawings/drawing1.xml"),
    ] {
        let (bytes, parts) = render_in(Renderer::new().resource_dir(&dir), source, format);
        assert_eq!(validate(&bytes), Vec::<String>::new(), "{format:?}");
        assert!(parts[part].contains("descr=\"Logo de Ñandú &amp; Cía\""), "{format:?}: {}", parts[part]);
    }
    // An image without a description has no attribute at all.
    let plain = source.replace(" alt=\"Logo de Ñandú & Cía\"", "");
    let (_, parts) = render_in(Renderer::new().resource_dir(&dir), &plain, Format::Docx);
    assert!(!parts["word/document.xml"].contains("descr="));
}

#[test]
fn tagged_pdf_describes_a_chart_by_its_description_then_its_title() {
    let alt = |source: &str| -> String {
        let (bytes, _) = render(source, Format::Pdf);
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let described = alt(&template(BAR, "title=\"Ventas\" alt=\"Ventas por trimestre en RD$\"", ""));
    assert!(described.contains("/Alt (Ventas por trimestre en RD$)"), "the description wins");
    let titled = alt(&template(BAR, "title=\"Ventas\"", ""));
    assert!(titled.contains("/Alt (Ventas)") && !titled.contains("/Alt (Chart)"), "the title describes it");
    let bare = alt(&template(BAR, "", ""));
    assert!(bare.contains("/Alt (Chart)"), "a chart without either keeps the generic text");
}

#[test]
fn a_chart_title_can_be_literal_or_an_expression() {
    let (_, literal) = render(&template(BAR, "title=\"Ventas (RD$) 2026\"", ""), Format::Docx);
    assert!(literal["word/charts/chart1.xml"].contains("<a:t>Ventas (RD$) 2026</a:t>"));
    let long = template(BAR, "", "").replace(
        "      dataset kind=category",
        "      titleExpression : \"Total: \" + $F{region}\n      dataset kind=category",
    );
    let (_, expr) = render(&long, Format::Docx);
    assert!(expr["word/charts/chart1.xml"].contains("<a:t>Total: Sur</a:t>"), "{}", expr["word/charts/chart1.xml"]);
}

#[test]
fn charts_are_pictures_unless_the_template_asks_for_native_ones() {
    let source = build(false, BAR, "title=\"Ventas\" alt=\"Ventas por trimestre\"", "");
    for (format, media, part) in [
        (Format::Docx, "word/media/", "word/document.xml"),
        (Format::Pptx, "ppt/media/", "ppt/slides/slide1.xml"),
        (Format::Xlsx, "xl/media/", "xl/drawings/drawing1.xml"),
    ] {
        let (bytes, parts) = render(&source, format);
        assert_eq!(validate(&bytes), Vec::<String>::new(), "{format:?}");
        assert!(names(&parts).iter().any(|n| n.starts_with(media) && n.ends_with(".png")), "{format:?}: a picture");
        assert!(!names(&parts).iter().any(|n| n.contains("/charts/") || n.contains("/embeddings/")), "{format:?}");
        // The description is on by default.
        assert!(parts[part].contains("descr=\"Ventas por trimestre\""), "{format:?}: {}", parts[part]);
    }
}

#[test]
fn what_office_charts_cannot_say_keeps_the_chart_a_picture() {
    // A chart theme and a pie label format are not Office chart settings.
    for source in [
        template(BAR, "theme=aegean", ""),
        pie_template("").replace("      plot\n", "      plot labelFormat=\"{0} {2}\"\n"),
    ] {
        let (_, parts) = render(&source, Format::Docx);
        assert!(!names(&parts).iter().any(|n| n.starts_with("word/charts/")), "{source}");
        assert!(names(&parts).iter().any(|n| n.starts_with("word/media/")), "{source}");
    }
}

#[test]
fn native_charts_keep_subtitle_colors_and_background() {
    let source = template(BAR, "title=\"Ventas\" subtitle=\"2026\" background=#112233 titleColor=#FF0000", "");
    let (bytes, parts) = render(&source, Format::Pptx);
    assert_eq!(validate(&bytes), Vec::<String>::new());
    let chart = &parts["ppt/charts/chart1.xml"];
    assert!(chart.contains("<a:t>Ventas</a:t>") && chart.contains("<a:t>2026</a:t>"), "{chart}");
    assert!(chart.contains("<a:srgbClr val=\"FF0000\"/>"), "title color: {chart}");
    assert!(chart.contains("<c:spPr><a:solidFill><a:srgbClr val=\"112233\"/>"), "background: {chart}");
}

#[test]
fn java_patterns_become_excel_formats() {
    for (pattern, code) in [
        ("'RD$' #,##0.00", "\"RD$\" #,##0.00"),
        ("\u{a4}#,##0", "\"RD$\"#,##0"),
        ("#,##0.0%", "#,##0.0%"),
        ("$#,##0.00", "$#,##0.00"),
        ("#,##0;(#,##0)", "#,##0;(#,##0)"),
    ] {
        let source = template(BAR, "", &format!("valueAxisTickLabelMask=\"{pattern}\""));
        let (bytes, parts) = render_in(Renderer::new().locale("es-DO"), &source, Format::Docx);
        assert_eq!(validate(&bytes), Vec::<String>::new(), "{pattern}");
        let want = format!("formatCode=\"{}\"", code.replace('"', "&quot;"));
        assert!(parts["word/charts/chart1.xml"].contains(&want), "{pattern} -> {code}: {}", parts["word/charts/chart1.xml"]);
    }
    // Scientific notation is left to Excel's General.
    let source = template(BAR, "", "valueAxisTickLabelMask=\"0.00E0\"");
    let (_, parts) = render(&source, Format::Docx);
    assert!(parts["word/charts/chart1.xml"].contains("<c:valAx>") && !parts["word/charts/chart1.xml"].contains("0.00E0"));
}

#[test]
fn chart_data_does_not_leak_into_links_or_the_pdf() {
    let plain = build(false, BAR, "title=\"Ventas\"", "");
    let native = build(true, BAR, "title=\"Ventas\"", "");
    for source in [&plain, &native] {
        let (pdf, _) = render(source, Format::Pdf);
        let text = String::from_utf8_lossy(&pdf);
        assert!(!text.contains("/Annots") && !text.contains("ChartMeta"));
    }
}

#[test]
fn excel_charts_with_long_names_and_many_points_stay_sound() {
    let long = "N".repeat(300);
    let rows: Vec<Value> = (0..600)
        .map(|i| json!({"region": if i % 2 == 0 { long.as_str() } else { "Sur" }, "quarter": format!("P{i}"), "sales": i as f64}))
        .collect();
    let source = template(BAR, "title=\"Muchos\"", "");
    let bytes = Renderer::new().render_json_as(&source, &Value::Array(rows), &json!({}), Format::Xlsx).unwrap();
    assert_eq!(validate(&bytes), Vec::<String>::new());
}

#[test]
fn native_pies_label_sections_by_name_and_axes_group_thousands() {
    let (_, parts) = render(&pie_template(""), Format::Docx);
    let pie = &parts["word/charts/chart1.xml"];
    assert!(pie.contains("<c:showCatName val=\"1\"/>") && pie.contains("<c:showPercent val=\"0\"/>"), "{pie}");
    let (_, parts) = render(&template(BAR, "", ""), Format::Docx);
    assert!(parts["word/charts/chart1.xml"].contains("<c:numFmt formatCode=\"#,##0\" sourceLinked=\"0\"/><c:majorTickMark"), "{}", parts["word/charts/chart1.xml"]);
}

#[test]
fn the_chart_marker_leaks_into_no_output() {
    let attrs = "title=\"Ventas\" alt=\"Ventas por trimestre\"";
    for native in [false, true] {
        let source = build(native, BAR, attrs, "");
        for format in [Format::Pdf, Format::Html, Format::Csv, Format::Xlsx, Format::Docx, Format::Pptx, Format::Ods, Format::Odt] {
            let bytes = Renderer::new().render_json_as(&source, &rows(), &json!({}), format).unwrap();
            let parts: Parts = if matches!(format, Format::Pdf | Format::Html | Format::Csv) {
                Parts::new()
            } else {
                crate::zip::tests::read(&bytes).into_iter().map(|(n, b)| (n, String::from_utf8_lossy(&b).into_owned())).collect()
            };
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("ChartMeta"), "{format:?} native={native}");
            for (name, body) in &parts {
                assert!(!body.contains("ChartMeta"), "{format:?} native={native}: {name}");
                // No link, anchor or bookmark appears for the chart.
                assert!(!body.contains("hlinkClick") && !body.contains("<w:hyperlink"), "{format:?}: {name}");
                assert!(!body.contains("definedName") || !body.contains("ChartMeta"), "{format:?}: {name}");
            }
        }
        // A PDF has no link annotations or outline for it.
        let pdf = Renderer::new().render_json_as(&source, &rows(), &json!({}), Format::Pdf).unwrap();
        let pdf = String::from_utf8_lossy(&pdf);
        assert!(!pdf.contains("/Subtype /Link") && !pdf.contains("/Subtype/Link") && !pdf.contains("/Outlines"), "native={native}");
    }
    // The property changes nothing in a PDF.
    let strip = |b: Vec<u8>| String::from_utf8_lossy(&b).lines().filter(|l| !l.contains("Date")).collect::<Vec<_>>().join("\n");
    let off = strip(Renderer::new().render_json_as(&build(false, BAR, attrs, ""), &rows(), &json!({}), Format::Pdf).unwrap());
    let on = strip(Renderer::new().render_json_as(&build(true, BAR, attrs, ""), &rows(), &json!({}), Format::Pdf).unwrap());
    assert_eq!(off.len(), on.len());
}
