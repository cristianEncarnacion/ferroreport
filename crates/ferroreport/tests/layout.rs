//! Band layout rules checked against JasperReports 7.1.1 on small templates: blank elements
//! that give their space back, elements printed again where a band continues, and how icon
//! labels lay out their label and icon, and frames place their children inside their padding;
//! and every stretch type, measured with 6.20.6 and 7.1.1, in bands, frames, element groups
//! and table rows.

use ferroreport::print::{PrintItem, PrintText};
use ferroreport::Renderer;

/// Every line of text in the document: (page, baseline, text).
fn lines(template: &str, rows: usize) -> Vec<(usize, f32, String)> {
    let report = ferroreport::parse(template).unwrap();
    let data = serde_json::Value::Array((1..=rows).map(|n| serde_json::json!({ "n": n })).collect());
    let records = ferroreport::data::records_from_json(&report, &data).unwrap();
    let doc = Renderer::new().fill(&report, &records, Default::default()).unwrap();
    fn walk(item: &PrintItem, page: usize, out: &mut Vec<(usize, f32, String)>) {
        match item {
            PrintItem::Text(PrintText { lines, .. }) => out.extend(lines.iter().map(|l| (page, l.baseline, l.text.clone()))),
            PrintItem::Cell(_, inner) => walk(inner, page, out),
            PrintItem::Group(items) | PrintItem::Paragraphs(_, items) => items.iter().for_each(|i| walk(i, page, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (page, p) in doc.pages.iter().enumerate() {
        p.items.iter().for_each(|i| walk(i, page + 1, &mut out));
    }
    out
}

fn first_lines(all: &[(usize, f32, String)], prefix: &str) -> Vec<(usize, f32)> {
    all.iter().filter(|l| l.2.starts_with(prefix)).map(|l| (l.0, l.1)).collect()
}

#[test]
fn a_blank_element_keeps_its_space_where_a_stretched_neighbour_overlaps_it() {
    // The static text never prints (isPrintRepeatedValues="false") and has
    // isRemoveLineWhenBlank. Nothing overlaps it in the design, but once the text field above
    // it has stretched and it has floated down, the frame beside it, which stretched too, does:
    // JasperReports keeps its 47 points, and the bands are 130 points apart (three to a page).
    let template = r#"<jasperReport name="keep" pageWidth="300" pageHeight="400" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <field name="n" class="java.lang.Integer"/>
        <detail><band height="60">
            <element kind="textField" x="0" y="5" width="120" height="0" fontName="DejaVu Sans" fontSize="10.0" textAdjust="StretchHeight"><expression><![CDATA["Row " + $F{n} + ": a long text that stretches its field over several lines and moves the elements below it down."]]></expression></element>
            <element kind="line" positionType="Float" x="0" y="8" width="120" height="1"/>
            <element kind="frame" positionType="Float" x="130" y="4" width="130" height="4">
                <element kind="textField" x="5" y="1" width="120" height="0" fontName="DejaVu Sans" fontSize="10.0" textAdjust="StretchHeight"><expression><![CDATA["Framed " + $F{n} + ": a long text that stretches the frame around it over several lines, and splits with it at the end of a page."]]></expression></element>
            </element>
            <element kind="staticText" positionType="Float" x="0" y="9" width="120" height="47" printRepeatedValues="false" removeLineWhenBlank="true"><text><![CDATA[Space remover]]></text></element>
        </band></detail>
    </jasperReport>"#;
    let rows = first_lines(&lines(template, 6), "Row ");
    assert_eq!(rows.iter().filter(|r| r.0 == 1).count(), 3, "{rows:?}");
    assert!((rows[1].1 - rows[0].1 - 130.0).abs() < 0.01, "{rows:?}");
}

#[test]
fn a_blank_element_gives_its_space_back_where_it_has_floated_to() {
    // The field beside the static text overlaps it in the design, but not where the static text
    // has floated to, under the stretched field: its 47 points go, and the bands are 25 points
    // apart, as in JasperReports 7.1.1. (JasperReports' stretch sample uses such a "space
    // remover"; keeping its space made that sample 21 pages long instead of 14.)
    let template = r#"<jasperReport name="remove" pageWidth="300" pageHeight="400" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <field name="n" class="java.lang.Integer"/>
        <detail><band height="60">
            <element kind="textField" x="0" y="5" width="120" height="0" fontName="DejaVu Sans" fontSize="10.0" textAdjust="StretchHeight"><expression><![CDATA["Row " + $F{n} + ": a text."]]></expression></element>
            <element kind="line" positionType="Float" x="0" y="8" width="120" height="1"/>
            <element kind="staticText" positionType="Float" x="0" y="9" width="120" height="47" printRepeatedValues="false" removeLineWhenBlank="true"><text><![CDATA[Space remover]]></text></element>
            <element kind="textField" x="130" y="5" width="120" height="16" fontName="DejaVu Sans" fontSize="10.0"><expression><![CDATA["Beside " + $F{n}]]></expression></element>
        </band></detail>
    </jasperReport>"#;
    let rows = first_lines(&lines(template, 2), "Row ");
    assert!((rows[1].1 - rows[0].1 - 25.0).abs() < 0.01, "{rows:?}");
}

#[test]
fn an_element_that_continues_is_not_printed_again_in_full() {
    // A frame with isPrintWhenDetailOverflows whose text goes on to the next page continues
    // there; it is not printed again from its start on top of its continuation (which made
    // JasperReports' stretch sample 21 pages long instead of 14). The line printed again keeps
    // the band's top: the continuation starts where it does in JasperReports 7.1.1, a point
    // above the text's first line on the first page.
    let words: Vec<String> = (1..140).map(|i| format!("w{i}")).collect();
    let template = format!(
        r#"<jasperReport name="reprint" pageWidth="300" pageHeight="400" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <field name="n" class="java.lang.Integer"/>
        <detail><band height="30">
            <element kind="line" positionType="Float" x="0" y="4" width="120" height="1" printWhenDetailOverflows="true"/>
            <element kind="frame" positionType="Float" x="130" y="4" width="130" height="4" printWhenDetailOverflows="true">
                <element kind="textField" x="5" y="1" width="120" height="0" fontName="DejaVu Sans" fontSize="10.0" textAdjust="StretchHeight"><expression><![CDATA["Framed " + $F{{n}} + " {} end"]]></expression></element>
                <box><pen lineWidth="1.0"/></box>
            </element>
        </band></detail>
    </jasperReport>"#,
        words.join(" ")
    );
    let all = lines(&template, 1);
    let framed = first_lines(&all, "Framed");
    assert_eq!(framed.len(), 1, "{framed:?}");
    let next = all.iter().filter(|l| l.0 == 2).map(|l| l.1).fold(f32::INFINITY, f32::min);
    assert!(all.iter().any(|l| l.0 == 2 && l.2.ends_with("end")), "{all:?}");
    assert!((next - framed[0].1 - (25.7 - 26.7)).abs() < 0.05, "{next} {framed:?}");
}

/// Every line of text on the first page: (x, baseline, text).
fn placed_lines(template: &str) -> Vec<(f32, f32, String)> {
    let report = ferroreport::parse(template).unwrap();
    let records = ferroreport::data::records_from_json(&report, &serde_json::json!([{}])).unwrap();
    let doc = Renderer::new().fill(&report, &records, Default::default()).unwrap();
    fn walk(item: &PrintItem, out: &mut Vec<(f32, f32, String)>) {
        match item {
            PrintItem::Text(PrintText { lines, .. }) => out.extend(lines.iter().map(|l| (l.x, l.baseline, l.text.clone()))),
            PrintItem::Cell(_, inner) => walk(inner, out),
            PrintItem::Group(items) | PrintItem::Paragraphs(_, items) => items.iter().for_each(|i| walk(i, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    doc.pages[0].items.iter().for_each(|i| walk(i, &mut out));
    out
}

/// An icon label (JRXML 7) at `x`, its label and its icon in DejaVu Sans, 8 and 10 points, with
/// 2 points of padding, in a box of 4.
fn icon_label(x: f32, width: f32, height: f32, attrs: &str, label: &str) -> String {
    let field = |kind: &str, size: f32, text: &str| {
        format!(
            r#"<{kind}TextField x="0" y="0" width="1" height="1" fontName="DejaVu Sans" fontSize="{size}" textAdjust="StretchHeight">
                <expression><![CDATA["{text}"]]></expression><box padding="2"/></{kind}TextField>"#
        )
    };
    format!(
        r#"<element kind="component" x="{x}" y="0" width="{width}" height="{height}">
            <component kind="iconLabel" {attrs}>{}{}<box padding="4"/></component></element>"#,
        field("label", 8.0, label),
        field("icon", 10.0, "»«")
    )
}

#[test]
fn icon_labels_are_sized_as_jasperreports_measures_them() {
    // Where JasperReports 7.1.1 draws each text (pdftotext -bbox). The label shrinks to its
    // text (labelFill None), or keeps the width the icon leaves it (Horizontal); the icon is as
    // wide as its text, half its font size (5) away from the label. 20 wide, no glyph of the
    // icon fits beside the label: the icon, wrapped, goes above it.
    let template = format!(
        r#"<jasperReport name="t" pageWidth="400" pageHeight="200" columnWidth="360" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <title height="60">{}{}{}</title></jasperReport>"#,
        icon_label(0.0, 160.0, 40.0, r#"iconPosition="End" labelFill="None""#, "Label"),
        icon_label(170.0, 160.0, 40.0, r#"iconPosition="Start" labelFill="Horizontal""#, "Wide"),
        icon_label(340.0, 20.0, 10.0, r#"iconPosition="Start""#, "Ab"),
    );
    let all = placed_lines(&template);
    let at = |text: &str| all.iter().find(|l| l.2 == text).unwrap_or_else(|| panic!("{text}: {all:?}"));
    let icons: Vec<f32> = all.iter().filter(|l| l.2 == "»«").map(|l| l.0).collect();
    assert_eq!(icons, [59.0, 196.0], "{all:?}");
    assert_eq!((at("Label").0, at("Wide").0), (26.0, 218.0), "{all:?}");
    let narrow: Vec<f32> = ["»", "«", "A", "b"].iter().map(|t| at(t).0).collect();
    assert_eq!(narrow, [366.0; 4], "{all:?}");
    // One above the other: », «, then the label 5 points under the icon. JasperReports' "A"
    // ends 19.03 points under its "«"; with DejaVu's descent (0.2358 em) at 8 and 10 points,
    // that puts their baselines 19.50 apart.
    let ys: Vec<f32> = ["»", "«", "A", "b"].iter().map(|t| at(t).1).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "{ys:?}");
    assert!((ys[2] - ys[1] - 19.50).abs() < 0.05, "{ys:?}");
}

#[test]
fn icon_labels_align_their_label_and_icon() {
    // Stretched with the band by the text field at the end, so that up and down shows. Where
    // JasperReports 7.1.1 draws each text (pdftotext -bbox, x and the bottom of the glyphs less
    // DejaVu's descent): centered and in the middle, at the right and the bottom, and one above
    // the other at the bottom (the icon, last, wrapped).
    let stretched = |x, width, height, attrs, label| {
        icon_label(x, width, height, attrs, label).replacen(
            r#"<element kind="component""#,
            r#"<element kind="component" stretchType="ContainerHeight""#,
            1,
        )
    };
    let template = format!(
        r#"<jasperReport name="t" pageWidth="400" pageHeight="200" columnWidth="360" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <title height="20">{}{}{}<element kind="textField" x="345" y="0" width="15" height="20" fontName="DejaVu Sans" fontSize="8.0" textAdjust="StretchHeight">
            <expression><![CDATA["1\n2\n3\n4\n5\n6\n7\n8"]]></expression></element></title></jasperReport>"#,
        stretched(0.0, 150.0, 20.0, r#"iconPosition="End" labelFill="None" hAlign="Center" vAlign="Middle""#, "Label"),
        stretched(160.0, 150.0, 20.0, r#"iconPosition="Start" labelFill="None" hAlign="Right" vAlign="Bottom""#, "Right"),
        stretched(320.0, 20.0, 10.0, r#"iconPosition="End" hAlign="Center" vAlign="Bottom""#, "Ab"),
    );
    let all = placed_lines(&template);
    // DejaVu's descent (0.2358 em) at 8 and 10 points.
    let (small, big) = (1.887, 2.358);
    let jasper = [
        ("Label", 72.0, 60.35 - small),
        ("Right", 300.0, 86.35 - small),
        ("A", 346.0, 36.35 - small),
        ("b", 346.0, 45.66 - small),
        ("»", 346.0, 66.68 - big),
        ("«", 346.0, 78.32 - big),
    ];
    for (text, x, baseline) in jasper {
        let l = all.iter().find(|l| l.2 == text).unwrap_or_else(|| panic!("{text}: {all:?}"));
        assert!((l.0 - x).abs() < 0.01 && (l.1 - baseline).abs() < 0.05, "{text}: {l:?}, not ({x}, {baseline})");
    }
    let icons: Vec<(f32, f32)> = all.iter().filter(|l| l.2 == "»«").map(|l| (l.0, l.1)).collect();
    assert_eq!(icons.len(), 2, "{all:?}");
    assert!((icons[0].0 - 105.0).abs() < 0.01 && (icons[0].1 - (62.68 - big)).abs() < 0.05, "{icons:?}");
    assert!((icons[1].0 - 278.0).abs() < 0.01 && (icons[1].1 - (88.68 - big)).abs() < 0.05, "{icons:?}");
}

/// Every line of text a fixture prints, with its own rows: (page, x, baseline, text).
fn fixture_lines(name: &str) -> Vec<(usize, f32, f32, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
    let report = ferroreport::parse(&std::fs::read_to_string(dir.join("report.jrxml")).unwrap()).unwrap();
    let data =
        std::fs::read_to_string(dir.join("data.json")).map_or(serde_json::json!([]), |s| serde_json::from_str(&s).unwrap());
    let records = ferroreport::data::records_from_json(&report, &data).unwrap();
    let doc = Renderer::new().fill(&report, &records, Default::default()).unwrap();
    fn walk(item: &PrintItem, page: usize, out: &mut Vec<(usize, f32, f32, String)>) {
        match item {
            PrintItem::Text(PrintText { lines, .. }) => out.extend(lines.iter().map(|l| (page, l.x, l.baseline, l.text.clone()))),
            PrintItem::Cell(_, inner) => walk(inner, page, out),
            PrintItem::Group(items) | PrintItem::Paragraphs(_, items) => items.iter().for_each(|i| walk(i, page, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (page, p) in doc.pages.iter().enumerate() {
        p.items.iter().for_each(|i| walk(i, page + 1, &mut out));
    }
    out
}

/// Checks that each text (the line that is exactly it, or else the first that starts with it) is
/// on the given page, at `x`, its
/// element's top at `top` (where JasperReports 6.20.6 and 7.1.1 put them: pdftotext -bbox, the
/// top of the glyphs less 1.519 for DejaVu Sans at 9 points). Every text is in that font and
/// size, so their baselines are all the same distance below their element's top.
fn assert_placed(all: &[(usize, f32, f32, String)], jasper: &[(&str, usize, f32, f32)]) {
    let mut below_top = None;
    for &(start, page, x, top) in jasper {
        let l = all
            .iter()
            .find(|l| l.3 == start)
            .or_else(|| all.iter().find(|l| l.3.starts_with(start)))
            .unwrap_or_else(|| panic!("{start}: {all:?}"));
        assert_eq!(l.0, page, "{start}: {l:?}");
        assert!((l.1 - x).abs() < 0.01, "{start}: {l:?}, not at x {x}");
        let d = *below_top.get_or_insert(l.2 - top);
        assert!((l.2 - top - d).abs() < 0.05, "{start}: {l:?}, not {d} below {top}");
    }
}

#[test]
fn frames_place_their_children_inside_their_padding() {
    // fixtures/66-frame-padding: padding per side, uniform, nested frames, a border without
    // padding (which moves nothing), and frames stretched by their texts, with what floats
    // below them.
    let all = fixture_lines("66-frame-padding");
    assert_placed(
        &all,
        &[
            ("DBORDER", 1, 290.0, 140.0),
            ("ATL", 1, 40.0, 30.0),
            ("BTL", 1, 300.0, 30.0),
            ("ABR", 1, 236.42, 116.0),
            ("CIN", 1, 39.0, 157.0),
            ("COUT", 1, 28.0, 238.0),
            ("EMIX", 1, 302.0, 217.0),
            ("A text field that stretches: it wraps over", 1, 25.0, 315.0),
            ("A text field that stretches:", 1, 290.0, 311.0),
            ("FFLOAT", 1, 25.0, 353.0),
            ("GBELOW", 1, 20.0, 389.0),
        ],
    );
}

#[test]
fn a_padded_frame_keeps_its_padding_on_every_page_it_is_split_over() {
    // fixtures/67-frame-padding-split: the third row's text goes on over two more pages; on
    // each, it starts under the frame's top padding (8) and stops above its bottom padding (6),
    // so 14, 23 and 2 of its lines go on the three pages, as in JasperReports.
    let all = fixture_lines("67-frame-padding-split");
    assert_placed(
        &all,
        &[
            ("R1", 1, 30.0, 30.0),
            ("R2", 1, 30.0, 70.0),
            ("R3", 1, 30.0, 117.0),
            ("line1 ", 1, 80.0, 117.0),
            ("boundary. line16 ", 2, 80.0, 28.0),
            ("boundary. line39 ", 3, 80.0, 28.0),
            ("R4", 3, 30.0, 75.0),
        ],
    );
    let in_text = |page: usize| all.iter().filter(|l| l.0 == page && (l.1 - 80.0).abs() < 0.01).count();
    // Page 1 also has the first row's line and the second row's two; page 3 the last row's.
    assert_eq!([in_text(1), in_text(2), in_text(3)], [1 + 2 + 14, 23, 2 + 1], "{all:?}");
}

#[test]
fn a_continued_frame_keeps_the_original_gap_below_its_children() {
    // JasperReports 6.20.6 moves the last two lines to the top of the frame. The 4 pt
    // above the field on page one do not become extra space below it on page two.
    let all = fixture_lines("98-frame-continuation");
    assert_placed(&all, &[("L0", 1, 20.0, 25.0), ("L22", 2, 20.0, 20.0), ("R1", 2, 20.0, 67.0), ("R5", 2, 20.0, 227.0)]);
}

#[test]
fn a_bottom_reprint_does_not_change_where_continued_text_starts() {
    let field = text(0.0, 18.0, 100.0, 14.0, 20, "");
    let side = rect(1, 110.0, 10.0, 30.0, 14.0, r#"positionType="FixRelativeToBottom" printWhenDetailOverflows="true""#);
    let frame = format!(r#"<element kind="frame" x="0" y="1" width="160" height="38">{field}{side}</element>"#);
    let all = lines(&stretch_report(40.0, 284.0, "", &frame), 1);
    let last = first_lines(&all, "L20");
    // The text starts 19 pt below the first page's margin and 8 pt below the second.
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].0, 2);
    assert!((all[0].1 - last[0].1 - 11.0).abs() < 0.01, "{last:?}");
}

#[test]
fn a_frame_that_does_not_fit_the_rest_of_the_page_moves_whole_to_the_next() {
    // fixtures/83-frame-move-next-page: frames pushed past the page's end by a text above them
    // (in the band, and in a frame that splits), and one beside a text in a band with
    // splitType="Immediate", start on the next page with all their lines, as in JasperReports
    // 6.20.6 and 7.1.1; the text that pushed them, or stood beside them, is printed before.
    let all = fixture_lines("83-frame-move-next-page");
    assert_placed(
        &all,
        &[
            ("F3 ", 1, 20.0, 180.0),
            ("frame of F3", 2, 24.0, 24.0),
            ("N1 ", 2, 23.0, 163.0),
            ("inner of N1", 3, 35.0, 25.0),
            ("innermost", 3, 37.0, 45.0),
            ("B3 ", 4, 20.0, 260.0),
            ("beside B3", 5, 184.0, 34.0),
            ("P2 ", 6, 20.0, 20.0),
            ("kept with P2", 6, 24.0, 72.0),
            ("G2", 6, 30.0, 188.0),
            ("G3", 7, 30.0, 78.0),
        ],
    );
    // Nothing of a frame that moved is printed on the page before.
    assert!(!all.iter().any(|l| l.0 == 1 && l.3 == "frame of F3"), "{all:?}");
    assert!(!all.iter().any(|l| l.0 == 4 && l.3 == "beside B3"), "{all:?}");
}

#[test]
fn a_frame_taller_than_the_page_still_splits() {
    // JasperReports refuses such a band; ferroreport prints what fits of the frame on a page
    // with nothing else on it rather than move it from page to page.
    let template = r#"<jasperReport name="tall" pageWidth="300" pageHeight="200" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <field name="n" class="java.lang.Integer"/>
        <detail><band height="300">
            <element kind="frame" x="0" y="0" width="260" height="300">
                <element kind="textField" x="0" y="0" width="200" height="14" fontName="DejaVu Sans" fontSize="9.0"><expression><![CDATA["Top " + $F{n}]]></expression></element>
                <element kind="textField" x="0" y="250" width="200" height="14" fontName="DejaVu Sans" fontSize="9.0"><expression><![CDATA["Bottom " + $F{n}]]></expression></element>
            </element>
        </band></detail>
    </jasperReport>"#;
    let all = lines(template, 1);
    let page = |text: &str| all.iter().find(|l| l.2 == text).map(|l| l.0);
    assert_eq!((page("Top 1"), page("Bottom 1")), (Some(1), Some(2)), "{all:?}");
}

#[test]
fn a_band_taller_than_the_page_leaves_no_empty_page_after_its_split_frame() {
    // The band above is 300 tall on a 200 page: once the frame has ended on the second
    // page, what is left of the band is only its design height, and printing that leftover
    // on a page of its own added a third, empty page.
    let template = r#"<jasperReport name="tall" pageWidth="300" pageHeight="200" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <field name="n" class="java.lang.Integer"/>
        <detail><band height="300">
            <element kind="frame" x="0" y="0" width="260" height="300">
                <element kind="textField" x="0" y="0" width="200" height="14" fontName="DejaVu Sans" fontSize="9.0"><expression><![CDATA["Top " + $F{n}]]></expression></element>
                <element kind="textField" x="0" y="250" width="200" height="14" fontName="DejaVu Sans" fontSize="9.0"><expression><![CDATA["Bottom " + $F{n}]]></expression></element>
            </element>
        </band></detail>
    </jasperReport>"#;
    let report = ferroreport::parse(template).unwrap();
    let data = serde_json::Value::Array(vec![serde_json::json!({ "n": 1 })]);
    let records = ferroreport::data::records_from_json(&report, &data).unwrap();
    let doc = Renderer::new().fill(&report, &records, Default::default()).unwrap();
    assert_eq!(doc.pages.len(), 2, "{:?}", doc.pages.iter().map(|p| p.items.len()).collect::<Vec<_>>());
    assert!(doc.pages.iter().all(|p| !p.items.is_empty()));
}

#[test]
fn texts_are_aligned_in_the_height_measured_when_filling() {
    // fixtures/78-fill-measured-valign: middle and bottom aligned texts whose fill-time lines
    // (Java's line breaking, AWT widths) are more than the lines printed. JasperReports centres
    // or bottom-aligns the printed lines in the height of the fill-time ones: where it puts the
    // top of each line's glyphs (pdftotext -bbox, the same in 6.20.6 and 7.1.1), by column.
    let all = fixture_lines("78-fill-measured-valign");
    let column = |x0: f32, x1: f32, top0: f32, top1: f32| -> Vec<(f32, String)> {
        all.iter().filter(|l| l.1 >= x0 && l.1 < x1 && l.2 >= top0 && l.2 < top1).map(|l| (l.2, l.3.clone())).collect()
    };
    // Each line's baseline is the same distance below the top of its glyphs in one font and size.
    let check = |lines: Vec<(f32, String)>, jasper: &[(&str, f32)]| {
        assert_eq!(lines.len(), jasper.len(), "{lines:?}");
        let d = lines[0].0 - jasper[0].1;
        for ((baseline, text), (want, top)) in lines.iter().zip(jasper) {
            assert_eq!(text, want);
            assert!((baseline - top - d).abs() < 0.05, "{text}: baseline {baseline}, not {d} below {top}");
        }
    };
    // Helvetica 12 (no font name): measured in DejaVu Sans as two lines, printed as one; below,
    // three lines measured, two printed, with one and a half and proportional (1.3) spacing.
    let mut helvetica = column(0.0, 130.0, 0.0, 320.0);
    helvetica.extend(column(130.0, 150.0, 380.0, 520.0));
    helvetica.extend(column(250.0, 260.0, 380.0, 520.0));
    check(
        helvetica,
        &[
            ("entire workbook", 58.554),
            ("entire workbook", 201.584),
            ("entire workbook,", 256.574),
            ("first sheet", 270.534),
            ("entire workbook,", 411.004),
            ("first sheet", 428.684),
            ("entire workbook,", 440.934),
            ("first sheet", 457.134),
        ],
    );
    check(column(0.0, 130.0, 320.0, 400.0), &[("entire", 328.062), ("workbook", 342.032)]);
    // DejaVu Sans 14, 90 wide: `"UpsideDown"` is measured as `UpsideDown` and `"` on lines of
    // their own.
    let printed = ["rotation=\"U", "psideDown\"", "textAlignme", "nt=\"Left\"", "verticalAlign", "ment=\"Midd", "le\""];
    let tops = [132.184, 148.474, 164.774, 181.074, 197.374, 213.664, 229.964];
    let mut dejavu = column(130.0, 150.0, 0.0, 380.0);
    let mut jasper: Vec<(&str, f32)> = printed.into_iter().zip(tops).collect();
    dejavu.extend(column(330.0, 350.0, 0.0, 380.0));
    jasper.extend(printed[..4].iter().copied().zip([290.884, 307.184, 323.474, 339.774]));
    dejavu.extend(column(430.0, 450.0, 0.0, 380.0));
    jasper.extend(printed[2..].iter().copied().zip([156.624, 172.924, 189.224, 205.514, 221.814]));
    check(dejavu, &jasper);
}

#[test]
fn table_and_crosstab_cells_place_their_contents_inside_their_padding() {
    // fixtures/68-cell-padding: table and crosstab cells are printed as frames.
    let all = fixture_lines("68-cell-padding");
    assert_placed(
        &all,
        &[
            ("THEAD", 1, 32.0, 28.0),
            ("TCELL", 1, 27.0, 55.0),
            ("TWO", 1, 27.0, 79.0),
            ("CA", 1, 85.0, 144.0),
            ("CB", 1, 145.0, 144.0),
            ("RA", 1, 29.0, 171.0),
            ("RB", 1, 29.0, 196.0),
            ("X1", 1, 90.0, 172.0),
            ("X2", 1, 150.0, 172.0),
            ("X3", 1, 90.0, 197.0),
        ],
    );
}

// Stretch types (#165, #114). Each template is measured with JasperReports 6.20.6 and 7.1.1
// (the same heights in both): a rectangle filled with #0000NN is element NN, and the numbers
// are where its fill starts on the page and how tall it is (pdfplumber). The text fields print
// "L1", "L2"... one per line, in DejaVu Sans 10 (11.6 points a line).

/// A rectangle without a border, filled with #0000`id`.
fn rect(id: u8, x: f32, y: f32, w: f32, h: f32, more: &str) -> String {
    format!(
        r##"<element kind="rectangle" mode="Opaque" x="{x}" y="{y}" width="{w}" height="{h}" backcolor="#0000{id:02X}" {more}><pen lineWidth="0.0"/></element>"##
    )
}

/// A text field that stretches to `lines` lines.
fn text(x: f32, y: f32, w: f32, h: f32, lines: usize, more: &str) -> String {
    let body: Vec<String> = (1..=lines).map(|i| format!("L{i}")).collect();
    format!(
        r#"<element kind="textField" x="{x}" y="{y}" width="{w}" height="{h}" textAdjust="StretchHeight" fontName="DejaVu Sans" fontSize="10" {more}><expression><![CDATA["{}"]]></expression></element>"#,
        body.join("\\n")
    )
}

fn group(members: &[String]) -> String {
    format!(r#"<element kind="elementGroup">{}</element>"#, members.concat())
}

/// A report with one detail band `height` tall holding `body`, on pages `page` tall. A small
/// rectangle at the band's top right marks where each band starts (it is also the element of
/// the band designed to end highest, which JasperReports measures a group's span from).
fn stretch_report(height: f32, page: f32, head: &str, body: &str) -> String {
    let top = rect(255, 550.0, 0.0, 4.0, 1.0, "");
    format!(
        r#"<jasperReport name="stretch" pageWidth="595" pageHeight="{page}" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">{head}
        <field name="n" class="java.lang.Integer"/>
        <detail><band height="{height}">{top}{body}</band></detail></jasperReport>"#
    )
}

/// Every filled rectangle with a colour #0000NN: (NN, page, top, height).
fn fills(template: &str, rows: usize) -> Vec<(u8, usize, f32, f32)> {
    let report = ferroreport::parse(template).unwrap();
    let data = serde_json::Value::Array((1..=rows).map(|n| serde_json::json!({ "n": n })).collect());
    let records = ferroreport::data::records_from_json(&report, &data).unwrap();
    let doc = Renderer::new().fill(&report, &records, Default::default()).unwrap();
    fn walk(item: &PrintItem, page: usize, out: &mut Vec<(u8, usize, f32, f32)>) {
        match item {
            PrintItem::Rect { y, h, fill: Some(c), .. } if c.r == 0 && c.g == 0 => out.push((c.b, page, *y, *h)),
            PrintItem::Cell(_, inner) => walk(inner, page, out),
            PrintItem::Group(items) | PrintItem::Paragraphs(_, items) => items.iter().for_each(|i| walk(i, page, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (page, p) in doc.pages.iter().enumerate() {
        p.items.iter().for_each(|i| walk(i, page + 1, &mut out));
    }
    out
}

/// Where a rectangle is printed, every time it is: (page, top, height).
type Placed<'a> = &'a [(usize, f32, f32)];

/// Checks where each rectangle (by id) is printed.
fn assert_fills(template: &str, rows: usize, jasper: &[(u8, Placed)]) {
    let all = fills(template, rows);
    for (id, expected) in jasper {
        let got: Vec<(usize, f32, f32)> = all.iter().filter(|f| f.0 == *id).map(|f| (f.1, f.2, f.3)).collect();
        let same = got.len() == expected.len()
            && got.iter().zip(expected.iter()).all(|(g, e)| g.0 == e.0 && (g.1 - e.1).abs() < 0.01 && (g.2 - e.2).abs() < 0.01);
        assert!(same, "rectangle {id}: {got:?}, JasperReports: {expected:?}");
    }
}

const STRETCH_TYPES: [&str; 7] = [
    "",
    r#"stretchType="RelativeToTallestObject""#,
    r#"stretchType="RelativeToBandHeight""#,
    r#"stretchType="ContainerHeight""#,
    r#"stretchType="ContainerBottom""#,
    r#"stretchType="ElementGroupHeight""#,
    r#"stretchType="ElementGroupBottom""#,
];

#[test]
fn container_bottom_keeps_the_gap_to_the_bottom_of_its_band() {
    // #165: a rectangle designed 4 points above the band's bottom ends 4 points above it.
    let body = [text(0.0, 0.0, 100.0, 16.0, 4, ""), rect(1, 110.0, 0.0, 40.0, 36.0, r#"stretchType="ContainerBottom""#)];
    assert_fills(&stretch_report(40.0, 842.0, "", &body.concat()), 2, &[(1, &[(1, 20.0, 67.0), (1, 91.0, 67.0)])]);

    // Every stretch type beside a text that grows by 31 points, in a band 39 points taller than
    // the text; and the same ending 11 points above the text's bottom. Alone in their band, the
    // elements that follow their group grow as much as the band.
    let mut body = vec![text(0.0, 5.0, 60.0, 16.0, 4, "")];
    for (i, s) in STRETCH_TYPES.iter().enumerate() {
        body.push(rect(1 + i as u8, 70.0 + 30.0 * i as f32, 5.0, 20.0, 16.0, s));
        body.push(rect(11 + i as u8, 300.0 + 30.0 * i as f32, 2.0, 20.0, 8.0, s));
    }
    let template = stretch_report(60.0, 842.0, "", &body.concat());
    let (at, above) = ([(1, 25.0, 16.0), (1, 116.0, 16.0)], [(1, 22.0, 8.0), (1, 113.0, 8.0)]);
    let (grown, grown_above) = ([(1, 25.0, 47.0), (1, 116.0, 47.0)], [(1, 22.0, 39.0), (1, 113.0, 39.0)]);
    let mut jasper: Vec<(u8, Placed)> = vec![(1, &at), (11, &above)];
    for i in 1..7u8 {
        jasper.push((1 + i, &grown));
        jasper.push((11 + i, &grown_above));
    }
    assert_fills(&template, 2, &jasper);
}

#[test]
fn container_bottom_counts_the_space_blank_elements_give_back() {
    // Blank elements with isRemoveLineWhenBlank above and below: ContainerBottom ends where
    // the band ends less what it was designed to keep below it.
    let blank = |y: f32| {
        format!(
            r#"<element kind="staticText" x="0" y="{y}" width="60" height="10" removeLineWhenBlank="true"><printWhenExpression><![CDATA[false]]></printWhenExpression><text><![CDATA[x]]></text></element>"#
        )
    };
    let body = [
        blank(0.0),
        text(0.0, 10.0, 60.0, 16.0, 4, ""),
        rect(1, 70.0, 10.0, 16.0, 16.0, STRETCH_TYPES[3]),
        rect(2, 92.0, 10.0, 16.0, 60.0, STRETCH_TYPES[4]),
        rect(3, 114.0, 10.0, 16.0, 40.0, STRETCH_TYPES[4]),
        rect(4, 136.0, 10.0, 16.0, 16.0, STRETCH_TYPES[1]),
        rect(5, 158.0, 10.0, 16.0, 16.0, STRETCH_TYPES[6]),
        blank(50.0),
        rect(6, 180.0, 62.0, 16.0, 4.0, r#"positionType="Float""#),
    ];
    assert_fills(
        &stretch_report(80.0, 842.0, "", &body.concat()),
        2,
        &[
            (1, &[(1, 30.0, 47.0), (1, 141.0, 47.0)]),
            (2, &[(1, 30.0, 91.0), (1, 141.0, 91.0)]),
            (3, &[(1, 30.0, 71.0), (1, 141.0, 71.0)]),
            (4, &[(1, 30.0, 16.0), (1, 141.0, 16.0)]),
            (5, &[(1, 30.0, 16.0), (1, 141.0, 16.0)]),
            (6, &[(1, 82.0, 4.0), (1, 193.0, 4.0)]),
        ],
    );
}

#[test]
fn elements_relative_to_the_tallest_object_grow_with_their_element_group() {
    // #114. A tall static rectangle (0 to 55) in the band: the band's elements as a group grow
    // by 20 (the text ends at 75 instead of 21), the band itself by 54.
    let mut body = vec![text(0.0, 5.0, 60.0, 16.0, 6, ""), rect(20, 64.0, 0.0, 4.0, 55.0, "")];
    for (i, s) in STRETCH_TYPES.iter().enumerate() {
        body.push(rect(1 + i as u8, 70.0 + 30.0 * i as f32, 5.0, 20.0, 16.0, s));
    }
    let (with_group, with_band) = ([(1, 25.0, 36.0), (1, 139.0, 36.0)], [(1, 25.0, 70.0), (1, 139.0, 70.0)]);
    assert_fills(
        &stretch_report(60.0, 842.0, "", &body.concat()),
        2,
        &[
            (2, &with_group),
            (3, &with_band),
            (4, &with_band),
            (5, &with_band),
            (6, &with_group),
            (7, &with_group),
            (20, &[(1, 20.0, 55.0), (1, 134.0, 55.0)]),
        ],
    );

    // Two element groups, each with its own text, and elements outside them: each grows with
    // its own group, those outside with the band's elements as a whole.
    let mut g1 = vec![text(0.0, 5.0, 60.0, 16.0, 2, "")];
    let mut g2 = vec![text(230.0, 10.0, 60.0, 16.0, 5, "")];
    let mut outside = Vec::new();
    for (i, s) in STRETCH_TYPES.iter().enumerate() {
        let x = 22.0 * i as f32;
        g1.push(rect(1 + i as u8, 70.0 + x, 5.0, 16.0, 16.0, s));
        g2.push(rect(11 + i as u8, 300.0 + x, 10.0, 16.0, 6.0, s));
        outside.push(rect(21 + i as u8, 70.0 + x, 40.0, 16.0, 10.0, s));
    }
    let body = [group(&g1), group(&g2), outside.concat()].concat();
    let band = |y: f32, h: f32| [(1, y, h), (1, y + 113.0, h)];
    let (g1_group, g1_band, g2_all, out_group, out_band) =
        (band(25.0, 24.0), band(25.0, 59.0), band(30.0, 49.0), band(60.0, 29.0), band(60.0, 53.0));
    assert_fills(
        &stretch_report(70.0, 842.0, "", &body),
        2,
        &[
            (2, &g1_group),
            (3, &g1_band),
            (4, &g1_band),
            (5, &g1_band),
            (6, &g1_group),
            (7, &g1_group),
            (12, &g2_all),
            (15, &g2_all),
            (16, &g2_all),
            (17, &g2_all),
            (22, &out_group),
            (23, &out_band),
            (25, &out_band),
            (26, &out_group),
            (27, &out_group),
        ],
    );
}

#[test]
fn element_groups_nest_and_push_down_what_floats_below_them() {
    // A group's elements grow before the band's height is known and push down what floats
    // below them; ElementGroupBottom ends as far below its designed end as the group grew.
    let g = [
        text(0.0, 5.0, 60.0, 16.0, 4, ""),
        rect(1, 70.0, 5.0, 16.0, 16.0, STRETCH_TYPES[1]),
        rect(2, 92.0, 20.0, 16.0, 6.0, &format!(r#"{} positionType="Float""#, STRETCH_TYPES[6])),
        rect(3, 114.0, 22.0, 16.0, 4.0, &format!(r#"{} positionType="Float""#, STRETCH_TYPES[5])),
    ];
    let body = [
        group(&g),
        rect(4, 70.0, 30.0, 16.0, 6.0, r#"positionType="Float""#),
        rect(5, 0.0, 30.0, 16.0, 6.0, r#"positionType="Float""#),
        rect(6, 140.0, 30.0, 16.0, 6.0, &format!(r#"{} positionType="Float""#, STRETCH_TYPES[4])),
        rect(7, 184.0, 30.0, 16.0, 6.0, STRETCH_TYPES[4]),
    ]
    .concat();
    assert_fills(
        &stretch_report(70.0, 842.0, "", &body),
        2,
        &[
            (1, &[(1, 25.0, 42.0), (1, 126.0, 42.0)]),
            (2, &[(1, 40.0, 32.0), (1, 141.0, 32.0)]),
            (3, &[(1, 42.0, 30.0), (1, 143.0, 30.0)]),
            (4, &[(1, 76.0, 6.0), (1, 177.0, 6.0)]),
            (5, &[(1, 81.0, 6.0), (1, 182.0, 6.0)]),
            (6, &[(1, 50.0, 37.0), (1, 151.0, 37.0)]),
            (7, &[(1, 50.0, 37.0), (1, 151.0, 37.0)]),
        ],
    );

    // A group inside a group: the outer one grows with the inner one's text.
    let inner = group(&[
        text(100.0, 5.0, 60.0, 16.0, 5, ""),
        rect(1, 170.0, 5.0, 16.0, 16.0, STRETCH_TYPES[5]),
        rect(2, 192.0, 8.0, 16.0, 4.0, STRETCH_TYPES[6]),
    ]);
    let outer = group(&[
        text(0.0, 5.0, 60.0, 16.0, 2, ""),
        rect(3, 70.0, 5.0, 16.0, 16.0, STRETCH_TYPES[5]),
        rect(4, 214.0, 5.0, 16.0, 4.0, STRETCH_TYPES[6]),
        inner,
    ]);
    let body = [outer, rect(5, 240.0, 5.0, 16.0, 16.0, STRETCH_TYPES[1])].concat();
    let tall = [(1, 25.0, 59.0), (1, 128.0, 59.0)];
    assert_fills(
        &stretch_report(60.0, 842.0, "", &body),
        2,
        &[
            (1, &tall),
            (2, &[(1, 28.0, 47.0), (1, 131.0, 47.0)]),
            (3, &tall),
            (4, &[(1, 25.0, 47.0), (1, 128.0, 47.0)]),
            (5, &tall),
        ],
    );
}

#[test]
fn frames_stretch_their_children_with_them() {
    // In a frame with a gap to its bottom, inside a band with a gap to its bottom.
    let mut inner = vec![text(0.0, 2.0, 60.0, 16.0, 5, "")];
    let mut beside = Vec::new();
    for (i, s) in STRETCH_TYPES.iter().enumerate() {
        inner.push(rect(1 + i as u8, 70.0 + 22.0 * i as f32, 2.0, 16.0, 16.0, s));
        beside.push(rect(11 + i as u8, 300.0 + 22.0 * i as f32, 5.0, 16.0, 30.0, s));
    }
    let body =
        format!(r#"<element kind="frame" x="10" y="5" width="240" height="40">{}</element>{}"#, inner.concat(), beside.concat());
    let band = |y: f32, h: f32| [(1, y, h), (1, y + 123.0, h)];
    let (f_ns, f_all, b_ns, b_all) = (band(27.0, 16.0), band(27.0, 59.0), band(25.0, 30.0), band(25.0, 73.0));
    let mut jasper: Vec<(u8, Placed)> = vec![(1, &f_ns), (11, &b_ns)];
    for i in 1..7u8 {
        jasper.push((1 + i, &f_all));
        jasper.push((11 + i, &b_all));
    }
    assert_fills(&stretch_report(80.0, 842.0, "", &body), 2, &jasper);

    // Frames that do not grow themselves but are stretched by their band (RelativeToBandHeight,
    // ContainerBottom) or their group (RelativeToTallestObject): their children that follow the
    // frame's height or bottom stretch with it; those that follow their group do not.
    let mut body = vec![text(0.0, 5.0, 60.0, 16.0, 6, "")];
    for (f, how) in [STRETCH_TYPES[2], STRETCH_TYPES[4], STRETCH_TYPES[1]].iter().enumerate() {
        let children: Vec<String> = STRETCH_TYPES
            .iter()
            .enumerate()
            .map(|(i, s)| rect((10 * f + i + 1) as u8, 2.0 + 18.0 * i as f32, 2.0, 14.0, 10.0, s))
            .collect();
        body.push(format!(
            r#"<element kind="frame" x="{}" y="5" width="130" height="30" {how}>{}</element>"#,
            80 + 140 * f,
            children.concat()
        ));
    }
    let band = |h: f32| [(1, 27.0, h), (1, 141.0, h)];
    let (same, by_band, by_group) = (band(10.0), band(64.0), band(50.0));
    let mut jasper: Vec<(u8, Placed)> = Vec::new();
    for f in 0..3u8 {
        let stretched = if f == 2 { &by_group } else { &by_band };
        for (i, follows) in [false, false, true, true, true, false, false].iter().enumerate() {
            jasper.push((10 * f + i as u8 + 1, if *follows { stretched } else { &same }));
        }
    }
    assert_fills(&stretch_report(60.0, 842.0, "", &body.concat()), 2, &jasper);
}

#[test]
fn a_group_that_continues_on_the_next_page_keeps_its_designed_span() {
    // StretchReport's outlines: lines that grow with their group's text, printed again where the
    // band continues. On the next page the group is still measured against all its elements as
    // designed, those already printed included (third group: its lines end where its text does).
    // A text that does not fit takes the room left on the page: the band's own
    // RelativeToTallestObject rectangle grows only to the bottom of that room less its
    // designed gap. (JasperReports also prints a third page with only the lines printed
    // again; ferroreport does not.)
    let line = |id: u8, x: f32, y: f32, h: f32| {
        rect(id, x, y, 2.0, h, r#"stretchType="ElementGroupHeight" positionType="Float" printWhenDetailOverflows="true""#)
    };
    let body = [
        group(&[line(1, 0.0, 5.0, 16.0), text(10.0, 5.0, 100.0, 16.0, 2, ""), line(2, 112.0, 5.0, 16.0)]),
        group(&[
            line(3, 0.0, 22.0, 16.0),
            text(10.0, 22.0, 100.0, 16.0, 14, r#"positionType="Float""#),
            line(4, 112.0, 22.0, 16.0),
        ]),
        group(&[
            line(5, 200.0, 5.0, 3.0),
            text(210.0, 5.0, 100.0, 0.0, 2, ""),
            text(220.0, 6.0, 100.0, 0.0, 14, r#"positionType="Float""#),
            line(6, 312.0, 5.0, 3.0),
        ]),
        rect(7, 400.0, 5.0, 10.0, 10.0, STRETCH_TYPES[1]),
    ]
    .concat();
    let all = fills(&stretch_report(40.0, 160.0, "", &body), 1);
    let on = |id: u8, page: usize| all.iter().filter(|f| f.0 == id && f.1 == page).map(|f| (f.2, f.3)).collect::<Vec<_>>();
    for (id, first, second) in [
        (1, (25.0, 24.0), (25.0, 16.0)),
        (3, (50.0, 90.0), (42.0, 82.0)),
        (5, (25.0, 115.0), (25.0, 83.0)),
        (6, (25.0, 115.0), (25.0, 83.0)),
    ] {
        assert_eq!((on(id, 1), on(id, 2)), (vec![first], vec![second]), "rectangle {id}");
    }
    assert_eq!(on(7, 1), vec![(25.0, 92.0)]);
}

#[test]
fn table_rows_grow_with_their_own_cells() {
    // #114: TableReport puts the cells that end in each row of a table band in an element group
    // of their own, and prints each cell as a floating frame with ElementGroupBottom. Here a
    // column group (2 lines) over two columns (3 lines and 1), between columns spanning both
    // header rows; the table footer the other way up (rows counted from the bottom).
    let styles: String = (1..=10).map(|i| format!(r##"<style name="S{i}" mode="Opaque" backcolor="#0000{i:02X}"/>"##)).collect();
    let cell = |tag: &str, style: u8, h: f32, w: f32, lines: usize, span: &str| {
        format!(
            r#"<{tag} style="S{style}" height="{h}" {span}>{}<box><pen lineWidth="0.0"/></box></{tag}>"#,
            text(0.0, 0.0, w, h, lines, r#"stretchType="ContainerHeight""#)
        )
    };
    let span2 = r#"rowSpan="2""#;
    let table = format!(
        r#"<element kind="component" x="0" y="0" width="500" height="10"><component kind="table">
            <datasetRun subDataset="ds"><dataSourceExpression><![CDATA[new net.sf.jasperreports.engine.JREmptyDataSource(1)]]></dataSourceExpression></datasetRun>
            <column kind="single" width="40">{}{}<detailCell height="10"/></column>
            <column kind="group" width="160">{}{}
                <column kind="single" width="80">{}{}<detailCell height="10"/></column>
                <column kind="single" width="80">{}{}<detailCell height="10"/></column>
            </column>
            <column kind="single" width="60">{}{}<detailCell height="10"/></column>
        </component></element>"#,
        cell("tableFooter", 9, 20.0, 40.0, 1, span2),
        cell("columnHeader", 1, 20.0, 40.0, 1, span2),
        cell("tableFooter", 6, 10.0, 160.0, 3, ""),
        cell("columnHeader", 2, 10.0, 160.0, 2, ""),
        cell("tableFooter", 7, 10.0, 80.0, 1, ""),
        cell("columnHeader", 3, 10.0, 80.0, 3, ""),
        cell("tableFooter", 8, 10.0, 80.0, 2, ""),
        cell("columnHeader", 4, 10.0, 80.0, 1, ""),
        cell("tableFooter", 10, 20.0, 60.0, 1, span2),
        cell("columnHeader", 5, 20.0, 60.0, 1, span2),
    );
    let head = format!(r#"{styles}<dataset name="ds"><field name="x" class="java.lang.String"/></dataset>"#);
    assert_fills(
        &stretch_report(10.0, 842.0, &head, &table),
        1,
        &[
            // Header: the group's cell grows with its own text; its columns float below it and
            // end level with the columns that span both rows.
            (1, &[(1, 20.0, 59.0)]),
            (2, &[(1, 20.0, 24.0)]),
            (3, &[(1, 44.0, 35.0)]),
            (4, &[(1, 44.0, 35.0)]),
            (5, &[(1, 20.0, 59.0)]),
            // Footer: the columns' row first, the group's cell below it.
            (6, &[(1, 113.0, 35.0)]),
            (7, &[(1, 89.0, 14.0)]),
            (8, &[(1, 89.0, 24.0)]),
            (9, &[(1, 89.0, 24.0)]),
            (10, &[(1, 89.0, 24.0)]),
        ],
    );
}

#[test]
fn a_stretching_text_with_nothing_to_print_keeps_its_height() {
    // 9 points high, less than a line of 8-point DejaVu Sans: a text that is measured grows to
    // 10 and the band with it. JasperReports 6.20.6 and 7.1.1 measure nothing for the empty
    // text, null with isBlankWhenNull, and HTML whose text is empty; a space takes a line, and
    // so does a lone line break (one, not two).
    let field = |markup: &str, value: &str| {
        format!(
            r#"<element kind="textField" x="0" y="0" width="100" height="9" fontName="DejaVu Sans" fontSize="8.0" textAdjust="StretchHeight" blankWhenNull="true" markup="{markup}"><expression><![CDATA[{value}]]></expression></element>"#
        )
    };
    let template = format!(
        r#"<jasperReport name="empty" pageWidth="300" pageHeight="400" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
        <field name="n" class="java.lang.Integer"/>
        <detail><band height="19">{}{}
            <element kind="textField" positionType="Float" x="0" y="9" width="100" height="10" fontName="DejaVu Sans" fontSize="8.0"><expression><![CDATA["Row " + $F{{n}}]]></expression></element>
        </band></detail>
    </jasperReport>"#,
        field("none", r#"$F{n} == 3 ? null : $F{n} == 4 ? " " : $F{n} == 5 ? "\n" : """#),
        field("html", r#"$F{n} == 2 ? "<b></b>" : """#),
    );
    let rows = first_lines(&lines(&template, 6), "Row ");
    let gaps: Vec<f32> = rows.windows(2).map(|w| w[1].1 - w[0].1).collect();
    // The texts of rows 4 and 5 float a point lower, under their grown fields, and their bands
    // are a point taller.
    assert_eq!(gaps, [19.0, 19.0, 20.0, 20.0, 19.0], "{rows:?}");
}

/// A report on 500-point pages with a 230-point title (or none) and a detail band of `band`.
fn under_title(attrs: &str, title: bool, group: &str, band: &str) -> String {
    let title = if title {
        r#"<title><band height="230"><staticText><reportElement x="0" y="0" width="200" height="20"/><text><![CDATA[Title]]></text></staticText></band></title>"#
    } else {
        r#"<pageHeader><band height="230"><staticText><reportElement x="0" y="0" width="200" height="20"/><text><![CDATA[Header]]></text></staticText></band></pageHeader>"#
    };
    let group = if group.is_empty() {
        String::new()
    } else {
        format!(
            r#"<group name="g" {group}><groupExpression><![CDATA[$F{{n}}]]></groupExpression><groupHeader><band height="20"><textField><reportElement x="0" y="0" width="200" height="20"/><textFieldExpression><![CDATA["Group " + $F{{n}}]]></textFieldExpression></textField></band></groupHeader></group>"#
        )
    };
    format!(
        r#"<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="t" pageWidth="300" pageHeight="500" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" {attrs}>
<style name="Base" isDefault="true" fontName="DejaVu Sans" fontSize="8"/>
<field name="n" class="java.lang.Integer"/>
{group}{title}<detail>{band}</detail></jasperReport>"#
    )
}

/// The page of each line that starts with one of `prefixes`, in order.
fn pages_of(template: &str, prefixes: &[&str]) -> Vec<(usize, String)> {
    lines(template, 2).into_iter().filter(|l| prefixes.iter().any(|p| l.2.starts_with(p))).map(|l| (l.0, l.2)).collect()
}

#[test]
fn a_band_that_does_not_fit_under_the_title_moves_to_the_next_page() {
    // As JasperReports 6.20.6 and 7.1.1 fill them (#200): the title counts as something on
    // the page, the page header does not; a band whose designed height does not fit under the
    // title starts on the next page, whatever its splitType, unless its first element fits
    // (Immediate); one with splitType="Prevent" whose design fits splits there all the same, the
    // title not being a band of the column; a group header's minHeightToStartNewPage counts.
    let row = r#"<textField><reportElement x="0" y="0" width="200" height="20"/><textFieldExpression><![CDATA["Row " + $F{n}]]></textFieldExpression></textField>"#;
    let tall = |split: &str| format!(r#"<band height="280" splitType="{split}">{row}</band>"#);
    let rows = |pages: [usize; 2]| vec![(pages[0], "Row 1".to_string()), (pages[1], "Row 2".to_string())];
    assert_eq!(pages_of(&under_title("", true, "", &tall("Stretch")), &["Row"]), rows([2, 3]));
    assert_eq!(pages_of(&under_title("", true, "", &tall("Prevent")), &["Row"]), rows([2, 3]));
    assert_eq!(pages_of(&under_title("", true, "", &tall("Immediate")), &["Row"]), rows([1, 2]));
    assert_eq!(pages_of(&under_title(r#"isTitleNewPage="true""#, true, "", &tall("Stretch")), &["Row"]), rows([2, 3]));
    let fits = format!(r#"<band height="200">{row}</band>"#);
    assert_eq!(pages_of(&under_title("", false, "", &fits), &["Row"]), rows([1, 2]));
    // A band that fits under the title by design but stretches past the page splits there.
    let lines: String = "L\\n".repeat(30);
    let stretching = format!(
        r#"<band height="200" splitType="Prevent">{row}<textField textAdjust="StretchHeight"><reportElement x="0" y="30" width="200" height="20"/><textFieldExpression><![CDATA["{lines}" + "End " + $F{{n}}]]></textFieldExpression></textField></band>"#
    );
    let ends = pages_of(&under_title("", true, "", &stretching), &["Row", "End"]);
    assert_eq!(ends.iter().map(|l| l.0).collect::<Vec<_>>(), [1, 2, 3, 3]);
    let small = format!(r#"<band height="40">{row}</band>"#);
    let grouped = pages_of(&under_title("", true, r#"minHeightToStartNewPage="300""#, &small), &["Group", "Row"]);
    assert_eq!(grouped.iter().map(|l| l.0).collect::<Vec<_>>(), [2, 2, 2, 2]);
}

#[test]
fn an_immediate_band_whose_first_element_does_not_fit_moves_whole() {
    // splitType="Immediate": the band starts where its first element (a line 22 points down)
    // fits. The fourth does not fit the 10 points left on the page, and goes whole to the next,
    // its text as far down from the top as the first band's, as in JasperReports 6.20.6 and
    // 7.1.1 (it used to leave an empty piece on the page and start the next at the line).
    let template = r#"<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="t" pageWidth="300" pageHeight="200" columnWidth="260" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
<style name="Base" isDefault="true" fontName="DejaVu Sans" fontSize="8"/>
<field name="n" class="java.lang.Integer"/>
<detail><band height="50" splitType="Immediate">
<textField><reportElement x="0" y="30" width="200" height="20"/><textFieldExpression><![CDATA["Row " + $F{n}]]></textFieldExpression></textField>
<line><reportElement x="0" y="22" width="200" height="1"/></line>
</band></detail></jasperReport>"#;
    let all = lines(template, 5);
    let at = |text: &str| all.iter().find(|l| l.2 == text).map(|l| (l.0, l.1)).unwrap();
    assert_eq!(at("Row 3").0, 1);
    assert_eq!(at("Row 4"), (2, at("Row 1").1));
}
