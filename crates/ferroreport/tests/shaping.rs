//! Right-to-left and complex scripts: shaping, bidirectional order, alignment as
//! JasperReports does it, and simple scripts left exactly as they were.

use ferroreport::print::{PrintItem, PrintLine};
use ferroreport::Renderer;

fn report(body: &str, font: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="shaping" whenNoDataType="AllSectionsNoDetail" pageWidth="420" pageHeight="400" columnWidth="400" leftMargin="10" rightMargin="10" topMargin="10" bottomMargin="10">
<style name="B" isDefault="true" fontName="{font}" fontSize="12"/>
<title><band height="300">{body}</band></title>
</jasperReport>"#
    )
}

fn text(y: u32, w: u32, align: &str, s: &str) -> String {
    format!(
        r#"<staticText><reportElement x="0" y="{y}" width="{w}" height="60"/><textElement textAlignment="{align}"/><text><![CDATA[{s}]]></text></staticText>"#
    )
}

/// The lines of every text drawn, element by element.
fn lines(renderer: &mut Renderer, template: &str) -> Vec<Vec<PrintLine>> {
    lines_of_rows(renderer, template, "[]")
}

/// The same for a template filled with the rows of a JSON array.
fn lines_of_rows(renderer: &mut Renderer, template: &str, rows: &str) -> Vec<Vec<PrintLine>> {
    fn walk(items: &[PrintItem], out: &mut Vec<Vec<PrintLine>>) {
        for item in items {
            match item {
                PrintItem::Text(t) => out.push(t.lines.clone()),
                PrintItem::Cell(_, inner) => walk(std::slice::from_ref(inner), out),
                PrintItem::Group(items) | PrintItem::Transform(_, items) | PrintItem::Paragraphs(_, items) => walk(items, out),
                _ => {}
            }
        }
    }
    let report = renderer.parse(template).unwrap();
    let records = ferroreport::data::records_from_json(&report, &serde_json::from_str(rows).unwrap()).unwrap();
    let doc = renderer.fill(&report, &records, Default::default()).unwrap();
    let mut out = Vec::new();
    for page in &doc.pages {
        walk(&page.items, &mut out);
    }
    out
}

#[test]
fn latin_text_is_not_shaped() {
    let mut r = Renderer::new();
    let body = text(0, 200, "Left", "Plain Latin text, wrapped over a few lines — ¿qué tal? Ελληνικά Кириллица");
    for element in lines(&mut r, &report(&body, "DejaVu Sans")) {
        assert!(element.iter().all(|l| l.shaped.is_none()));
    }
}

#[test]
fn right_to_left_text_keeps_jasper_alignment() {
    let mut r = Renderer::new();
    let body = [
        text(0, 400, "Left", "שלום עולם 123 abc"),
        text(60, 400, "Right", "שלום עולם 123 abc"),
        text(120, 120, "Justified", "זהו טקסט עברי ארוך שנשבר לכמה שורות בתוך התיבה"),
        text(180, 400, "Left", "Hello שלום world"),
    ]
    .concat();
    let all = lines(&mut r, &report(&body, "DejaVu Sans"));
    // Left is left and right is right, whatever the direction (as JasperReports draws it).
    let left = &all[0][0];
    assert!(left.shaped.as_ref().unwrap().rtl);
    assert!((left.x - 10.0).abs() < 1e-3, "{}", left.x);
    let right = &all[1][0];
    assert!((right.x + right.width - 410.0).abs() < 1e-3);
    // Justified: full lines fill the box, the paragraph's last line sits on the right.
    let justified = &all[2];
    assert!(justified.len() > 1);
    let first = &justified[0];
    assert!((first.x - 10.0).abs() < 1e-2 && (first.width - 120.0).abs() < 0.5, "{first:?}");
    let last = justified.last().unwrap();
    assert!((last.x + last.width - 130.0).abs() < 1e-2, "{last:?}");
    // A paragraph that starts left to right runs left to right.
    assert!(!all[3][0].shaped.as_ref().unwrap().rtl);
}

#[test]
fn arabic_wraps_at_spaces_and_joins() {
    let mut r = Renderer::new();
    let body = text(0, 120, "Left", "هذا نص عربي طويل يلتف على عدة أسطر في الصندوق");
    let all = lines(&mut r, &report(&body, "DejaVu Sans"));
    let element = &all[0];
    assert!(element.len() >= 3, "{element:?}");
    for l in element {
        let shaped = l.shaped.as_ref().unwrap();
        assert!(l.width <= 120.0 + 1e-3);
        // Joined letters take contextual forms, not the nominal glyph of the character.
        assert!(shaped.glyphs.len() <= l.text.chars().count());
    }
    let rejoined: Vec<&str> = element.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(rejoined.join(" "), "هذا نص عربي طويل يلتف على عدة أسطر في الصندوق");
}

#[test]
fn html_says_which_lines_run_right_to_left() {
    let mut r = Renderer::new();
    let template = report(&text(0, 400, "Left", "مرحبا بالعالم 2024"), "DejaVu Sans");
    let report = r.parse(&template).unwrap();
    let doc = r.fill(&report, &[], Default::default()).unwrap();
    let html = String::from_utf8(r.export(&doc, ferroreport::Format::Html).unwrap()).unwrap();
    assert!(html.contains("direction=\"rtl\""));
    assert!(html.contains("مرحبا بالعالم 2024"));
}

/// Devanagari and Thai need a font that has them; the bundled DejaVu does not. GNU FreeSerif
/// (fonts-freefont-ttf) is used when it is installed.
fn free_serif() -> Option<Vec<u8>> {
    std::fs::read("/usr/share/fonts/truetype/freefont/FreeSerif.ttf").ok()
}

#[test]
fn devanagari_and_thai_are_shaped_and_broken() {
    let Some(font) = free_serif() else {
        eprintln!("FreeSerif is not installed: skipped");
        return;
    };
    let mut r = Renderer::new();
    r.register_font("FreeSerif", false, false, font).unwrap();
    let body = [text(0, 400, "Left", "हिन्दी क्ष श्री"), text(60, 120, "Left", "สวัสดีครับเราไปโรงเรียนด้วยกันในวันจันทร์")].concat();
    let all = lines(&mut r, &report(&body, "FreeSerif"));
    let hindi = &all[0][0];
    let shaped = hindi.shaped.as_ref().unwrap();
    assert!(!shaped.rtl);
    // Conjuncts make fewer glyphs than characters; the vowel sign ि of हि is drawn first.
    assert!(shaped.glyphs.len() < hindi.text.chars().count());
    let first = shaped.clusters(&hindi.text).next().unwrap();
    assert_eq!(first.0, "हि");
    assert_eq!(first.1.len(), 2);
    // Thai has no spaces: lines break between syllables, never inside a cluster.
    let thai = &all[1];
    assert!(thai.len() > 1, "{thai:?}");
    for l in thai {
        assert!(l.width <= 120.0 + 1e-3);
        let c = l.text.chars().next().unwrap();
        // No line starts with a combining vowel or tone mark.
        assert!(!matches!(c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E), "{}", l.text);
    }
    assert_eq!(thai.iter().map(|l| l.text.as_str()).collect::<String>(), "สวัสดีครับเราไปโรงเรียนด้วยกันในวันจันทร์");
}

/// The lines `body` prints as, the pieces of a line (one per style and tab segment) joined.
fn printed(renderer: &mut Renderer, body: &str, font: &str) -> Vec<String> {
    let mut out: Vec<(f32, String)> = Vec::new();
    for l in lines(renderer, &report(body, font)).into_iter().flatten() {
        match out.last_mut() {
            Some((baseline, line)) if (*baseline - l.baseline).abs() < 1e-3 => line.push_str(&l.text),
            _ => out.push((l.baseline, l.text)),
        }
    }
    out.into_iter().map(|(_, line)| line).collect()
}

/// A text `w` wide with `settings`, its `<textElement>`.
fn element(w: u32, settings: &str, s: &str) -> String {
    format!(
        r#"<staticText><reportElement x="0" y="0" width="{w}" height="190"/>{settings}<text><![CDATA[{s}]]></text></staticText>"#
    )
}

/// Text with markup, paragraph settings or tabs is laid out on its own path, and breaks
/// between the same words as plain text.
#[test]
#[cfg(feature = "dictionary-breaks")]
fn styled_indented_and_tabbed_text_breaks_between_words() {
    let mut r = Renderer::new();
    // "The Lao language has no spaces between words", in the Lao of DejaVu Sans.
    let words = "ພາສາລາວບໍ່ມີຍະຫວ່າງລະຫວ່າງຄຳສັບ";
    let want = ["ພາສາລາວບໍ່ມີ", "ຍະຫວ່າງ", "ລະຫວ່າງຄຳສັບ"];
    let underlined = |open: &str, close: &str| words.replace("ວ່າງລະ", &format!("ວ່າ{open}ງລະ{close}"));
    for (w, settings, s) in [
        (80, "", words.to_string()),
        (80, r#"<textElement markup="styled"/>"#, words.to_string()),
        // A style that starts and ends inside words does not break them.
        (80, r#"<textElement markup="styled"/>"#, underlined(r#"<style isUnderline="true">"#, "</style>")),
        (80, r#"<textElement markup="html"/>"#, words.to_string()),
        (80, r#"<textElement markup="html"/>"#, underlined("<u>", "</u>")),
        (90, r#"<textElement><paragraph leftIndent="10"/></textElement>"#, words.to_string()),
    ] {
        assert_eq!(printed(&mut r, &element(w, settings, &s), "DejaVu Sans"), want, "{settings} {s}");
    }
    // "Note", then the text from the second tab stop on.
    let tabbed = printed(&mut r, &element(130, "", &format!("ໝາຍເຫດ\t{words}")), "DejaVu Sans");
    assert_eq!(tabbed, ["ໝາຍເຫດພາສາ", "ລາວບໍ່ມີຍະຫວ່າງລະຫວ່າງ", "ຄຳສັບ"]);
}

/// In a word it does not know the dictionary may break before a tone mark or a vowel sign: a
/// line does not start there, with markup or without.
#[test]
fn no_line_starts_with_a_mark() {
    let mut r = Renderer::new();
    // Words with letters missing, such as "customer" (ລູກຄ້າ) in the middle.
    let words = "ສນ້ຳລຄ້ານ້ຫຼາຍ";
    let styled = r#"<textElement markup="styled"/>"#;
    // A style that starts inside a cluster, before its mark.
    let inside = |at: usize| format!("{}<style isUnderline=\"true\">{}</style>", &words[..at], &words[at..]);
    for (settings, text) in [
        ("", words.to_string()),
        (styled, words.to_string()),
        (r#"<textElement><paragraph leftIndent="1"/></textElement>"#, words.to_string()),
        (styled, inside(6)),
        (styled, inside(18)),
        (styled, inside(33)),
    ] {
        for w in 20..80 {
            let lines = printed(&mut r, &element(w, settings, &text), "DejaVu Sans");
            assert_eq!(lines.concat(), words);
            for l in &lines {
                let c = l.chars().next().unwrap();
                assert!(!matches!(c as u32, 0x0EB1 | 0x0EB4..=0x0EBC | 0x0EC8..=0x0ECE), "{settings} {w}: {lines:?}");
            }
        }
    }
}

/// The PDF breaks where the text was measured: a line more would not fit in the room it was
/// given, and the end of the text would be missing.
/// A text that goes on over the next page is broken again up to where the page cut it: with the
/// words of the whole text, or its last line could be one more than there is room for.
#[test]
fn text_that_goes_on_over_pages_is_all_printed() {
    let mut r = Renderer::new();
    let written = "ພາສາລາວບໍ່ມີຍະຫວ່າງລະຫວ່າງຄຳສັບບໍລິສັດມະຫາຊົນຈຳກັດສິນຄ້າລາຄາໃຫ້ລູກຄ້າ";
    for paragraph in [r#"<paragraph leftIndent="5"/>"#, r#"<paragraph tabStopWidth="20"/>"#, ""] {
        for markup in ["none", "styled"] {
            for width in 30..46 {
                let template = format!(
                    r#"<jasperReport name="t" whenNoDataType="AllSectionsNoDetail" pageWidth="300" pageHeight="122" columnWidth="280" leftMargin="10" rightMargin="10" topMargin="10" bottomMargin="10"><title><band height="20" splitType="Stretch"><textField textAdjust="StretchHeight"><reportElement x="0" y="0" width="{width}" height="20"/><textElement markup="{markup}"><font fontName="DejaVu Sans" size="11"/>{paragraph}</textElement><textFieldExpression><![CDATA["{written}"]]></textFieldExpression></textField></band></title></jasperReport>"#
                );
                let printed: String = lines(&mut r, &template).into_iter().flatten().map(|l| l.text).collect();
                assert_eq!(printed, written, "{paragraph} {markup} {width}");
            }
        }
    }
}

#[test]
fn words_next_to_punctuation_are_all_printed() {
    let mut r = Renderer::new();
    // "Company (public) limited, goods (kip) price 1,250 for customers."
    let words = "ບໍລິສັດ(ມະຫາຊົນ)ຈຳກັດ,ສິນຄ້າ(ກີບ)ລາຄາ1,250ໃຫ້ລູກຄ້າ";
    for settings in [
        "",
        r#"<textElement markup="styled"/>"#,
        r#"<textElement markup="html"/>"#,
        r#"<textElement><paragraph leftIndent="1"/></textElement>"#,
    ] {
        for w in 40..200 {
            assert_eq!(printed(&mut r, &element(w, settings, words), "DejaVu Sans").concat(), words, "{settings} {w}");
        }
    }
}

/// A number stays whole, though no space parts it from the words around it.
#[test]
#[cfg(feature = "dictionary-breaks")]
fn numbers_next_to_words_are_not_broken() {
    let mut r = Renderer::new();
    // "Price 1,250.50 kip."
    let words = "ລາຄາ1,250.50ກີບ";
    for settings in ["", r#"<textElement markup="styled"/>"#, r#"<textElement><paragraph leftIndent="1"/></textElement>"#] {
        let lines = printed(&mut r, &element(70, settings, words), "DejaVu Sans");
        assert_eq!(lines, ["ລາຄາ", "1,250.50ກີບ"], "{settings}");
    }
}

/// The lines JasperReports 6.20.6 prints in a Thai Java runtime (`-Duser.language=th`), with
/// `net.sf.jasperreports.export.pdf.force.linebreak.policy`.
#[test]
#[cfg(feature = "dictionary-breaks")]
fn thai_lines_end_at_the_same_words_as_in_jasperreports() {
    let Some(font) = free_serif() else {
        eprintln!("FreeSerif is not installed: skipped");
        return;
    };
    let mut r = Renderer::new();
    r.register_font("FreeSerif", false, false, font).unwrap();
    // "The company informs you that sales in January rose from the month before, because
    // customers ordered more goods."
    let words = "บริษัทขอเรียนให้ท่านทราบว่ายอดขายในเดือนมกราคมเพิ่มขึ้นจากเดือนก่อนเนื่องจากลูกค้าสั่งซื้อสินค้ามากขึ้น";
    let red = words.replace("ยอดขาย", r##"ยอ<style forecolor="#CC0000">ดขา</style>ย"##);
    let plain = ["บริษัทขอเรียนให้ท่านทราบว่ายอดขาย", "ในเดือนมกราคมเพิ่มขึ้นจากเดือนก่อน", "เนื่องจากลูกค้าสั่งซื้อสินค้ามากขึ้น"];
    for (w, settings, s, want) in [
        (170, "", words.to_string(), &plain[..]),
        (170, r#"<textElement markup="styled"/>"#, red, &plain),
        (170, r#"<textElement markup="html"/>"#, words.replace("ยอดขาย", "ยอ<u>ดขา</u>ย"), &plain),
        (
            170,
            r#"<textElement><paragraph firstLineIndent="20"/></textElement>"#,
            words.to_string(),
            &["บริษัทขอเรียนให้ท่านทราบว่ายอด", "ขายในเดือนมกราคมเพิ่มขึ้นจากเดือน", "ก่อนเนื่องจากลูกค้าสั่งซื้อสินค้ามากขึ้น"],
        ),
        (
            170,
            r#"<textElement><paragraph leftIndent="10" rightIndent="15"/></textElement>"#,
            words.to_string(),
            &["บริษัทขอเรียนให้ท่านทราบว่ายอด", "ขายในเดือนมกราคมเพิ่มขึ้นจาก", "เดือนก่อนเนื่องจากลูกค้าสั่งซื้อ", "สินค้ามากขึ้น"],
        ),
        (
            200,
            "",
            format!("หมายเหตุ\t{words}"),
            &["หมายเหตุบริษัทขอเรียนให้ท่านทราบ", "ว่ายอดขายในเดือนมกราคมเพิ่มขึ้นจากเดือน", "ก่อนเนื่องจากลูกค้าสั่งซื้อสินค้ามากขึ้น"],
        ),
    ] {
        assert_eq!(printed(&mut r, &element(w, settings, &s), "FreeSerif"), want, "{settings} {s}");
    }
}

/// A zero-width space is a break the text asks for in these scripts, whatever its settings.
#[test]
fn lines_break_at_zero_width_spaces() {
    let mut r = Renderer::new();
    // "Vocabulary", one word to the dictionary, and a price.
    let words = "ຄຳ\u{200B}ສັບຄຳ\u{200B}ສັບລາຄາ\u{200B}100";
    for settings in ["", r#"<textElement markup="styled"/>"#, r#"<textElement><paragraph leftIndent="1"/></textElement>"#] {
        let lines = printed(&mut r, &element(54, settings, words), "DejaVu Sans");
        assert_eq!(lines, ["ຄຳ\u{200B}ສັບຄຳ\u{200B}", "ສັບລາຄາ\u{200B}", "100"], "{settings}");
    }
}

/// Characters a font lacks are drawn in another font only when asked (`font_fallback`), as a
/// JasperReports font set does: the longest run one font has, in the first font that has it.
#[test]
fn missing_characters_fall_back_to_another_font() {
    let template = report(&text(0, 400, "Left", "Serif ⤴ then ★ star, عربي"), "DejaVu Serif");
    let pdf = |r: &mut Renderer| {
        let report = r.parse(&template).unwrap();
        let doc = r.fill(&report, &[], Default::default()).unwrap();
        r.to_pdf(&doc).unwrap()
    };
    let has = |pdf: &[u8], name: &[u8]| pdf.windows(name.len()).any(|w| w == name);
    let mut plain = Renderer::new();
    assert_eq!(lines(&mut plain, &template).len(), 1);
    assert!(!has(&pdf(&mut plain), b"DejaVuSans"));
    let mut fallback = Renderer::new().font_fallback(true);
    let runs: Vec<String> = lines(&mut fallback, &template).iter().flatten().map(|l| l.text.clone()).collect();
    // DejaVu Serif has the arrow, DejaVu Sans the star and the Arabic letters (shaped).
    assert_eq!(runs[0], "Serif ⤴ then ");
    assert_eq!(runs[1..].concat(), "★ star, عربي");
    assert!(has(&pdf(&mut fallback), b"DejaVuSans"));
}

/// Hyphenation is ferroreport's own and is set for a report: by its `ferroreport.text.hyphenate`
/// property, or by the parameter of the same name when rendering.
#[test]
fn reports_ask_for_hyphenation() {
    let body = text(0, 70, "Left", "Internationalization requires responsibility");
    let hyphens = |template: &str, params: serde_json::Value| -> (usize, Vec<String>) {
        let mut r = Renderer::new();
        let report = r.parse(template).unwrap();
        let params = ferroreport::params_from_json(&report, &params).unwrap();
        let doc = r.fill(&report, &[], params).unwrap();
        let mut n = 0;
        fn walk(items: &[PrintItem], n: &mut usize) {
            for item in items {
                match item {
                    PrintItem::Text(t) => *n += t.lines.iter().filter(|l| l.text.ends_with('-')).count(),
                    PrintItem::Cell(_, inner) => walk(std::slice::from_ref(inner), n),
                    PrintItem::Group(items) => walk(items, n),
                    _ => {}
                }
            }
        }
        walk(&doc.pages[0].items, &mut n);
        (n, report.warnings.clone())
    };
    let plain = report(&body, "DejaVu Sans");
    assert_eq!(hyphens(&plain, serde_json::json!({})).0, 0);
    // Asked for by the template...
    let asked = plain.replace("<style ", r#"<property name="ferroreport.text.hyphenate" value="true"/><style "#);
    assert!(hyphens(&asked, serde_json::json!({})).0 > 0);
    // ...or by the render, which can also turn it off.
    assert!(hyphens(&plain, serde_json::json!({"ferroreport.text.hyphenate": "en"})).0 > 0);
    assert_eq!(hyphens(&asked, serde_json::json!({"ferroreport.text.hyphenate": "false"})).0, 0);
    // On an element it is not read, and the template says so.
    let on_element = plain
        .replace(r#"height="60"/>"#, r#"height="60"><property name="ferroreport.text.hyphenate" value="true"/></reportElement>"#);
    let (n, warnings) = hyphens(&on_element, serde_json::json!({}));
    assert_eq!(n, 0);
    assert!(warnings.iter().any(|w| w.contains("ferroreport.text.hyphenate")), "{warnings:?}");
}

#[test]
fn a_subreports_locale_does_not_change_the_parents_hyphenation() {
    let words = "Internationalization requires responsibility";
    let subreport = r#"<subreport><reportElement x="0" y="70" width="70" height="1"/>
      <subreportParameter name="REPORT_LOCALE"><subreportParameterExpression>"ja_JP"</subreportParameterExpression></subreportParameter>
      <subreportExpression>"empty.jasper"</subreportExpression>
    </subreport>"#;
    let body = [text(0, 70, "Left", words), subreport.to_string(), text(100, 70, "Left", words)].concat();
    let template =
        report(&body, "DejaVu Sans").replace("<style ", r#"<property name="ferroreport.text.hyphenate" value="true"/><style "#);
    let empty = r#"<jasperReport name="empty" pageWidth="100" pageHeight="100" columnWidth="100" leftMargin="0" rightMargin="0" topMargin="0" bottomMargin="0" whenNoDataType="AllSectionsNoDetail"><title><band height="1"/></title></jasperReport>"#;
    let mut renderer = Renderer::new().resource("empty.jrxml", empty.as_bytes());
    let got = lines(&mut renderer, &template);
    let texts: Vec<Vec<&str>> = got.iter().map(|element| element.iter().map(|line| line.text.as_str()).collect()).collect();
    assert_eq!(texts.len(), 2);
    assert!(texts[0].iter().any(|line| line.ends_with('-')));
    assert_eq!(texts[0], texts[1]);
}

/// Every line of fixture 111 ends where JasperReports 6.20.6 ends it in a Thai Java runtime.
/// `tools/compare.py` cannot see it: the fixture is APPROXIMATE, for its marks, so only its page
/// count is compared.
#[test]
#[cfg(feature = "dictionary-breaks")]
fn thai_lines_end_where_jasperreports_ends_them() {
    let Some(font) = free_serif() else {
        eprintln!("FreeSerif is not installed: skipped");
        return;
    };
    let mut r = Renderer::new();
    r.register_font("FreeSerif", false, false, font).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/111-thai-line-breaks");
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let all = lines_of_rows(&mut r, &read("report.jrxml"), &read("data.json"));
    let all: Vec<Vec<&str>> = all.iter().map(|element| element.iter().map(|l| l.text.trim_end()).collect()).collect();
    let expected: [&[&str]; 11] = [
        &[
            "บริษัทขอเรียนให้ท่านทราบว่าย",
            "อดขายในเดือนมกราคมเพิ่มขึ้น",
            "จากเดือนก่อน เนื่องจากลูกค้าสั่ง",
            "ซื้อสินค้าผ่านทางเว็บไซต์มากขึ้น",
            "และสาขาในต่างจังหวัดเปิดให้",
            "บริการทุกวัน",
        ],
        &[
            "บริษัทขอเรียนให้ท่านทราบ",
            "ว่ายอดขายในเดือนมกราคม",
            "เพิ่มขึ้นจากเดือนก่อน",
            "เนื่องจากลูกค้าสั่งซื้อสินค้า",
            "ผ่านทางเว็บไซต์มากขึ้น และ",
            "สาขาในต่างจังหวัดเปิดให้",
            "บริการทุกวัน",
        ],
        &[
            "บริษัทขอเรียนให้ท่านทราบว่ายอดขายในเดือน",
            "มกราคมเพิ่มขึ้นจากเดือนก่อน เนื่องจากลูกค้าสั่ง",
            "ซื้อสินค้าผ่านทางเว็บไซต์มากขึ้น และสาขาใน",
            "ต่างจังหวัดเปิดให้บริการทุกวัน",
        ],
        &["ราคา 1,250 บาทต่อชิ้น สั่งครบ100ชิ้นลด10% ใช้ได้", "กับWindowsและLinux (ดูรายละเอียดด้านล่าง)"],
        &["ลูกค้าหลายๆคนในกรุงเทพฯต้องการใบเสร็จรับเงิน/ใบ", "กำกับภาษี", "ย่อหน้าที่สอง: กรุณาติดต่อฝ่ายบัญชีภายในเจ็ดวัน"],
        &["นักเรียนไปโรงเรียนด้วยกัน", "ทุกวันจันทร์ถึงวันศุกร์"],
        &["นักเรียนไปโรงเรียนด้วยกันทุกวันจันทร์ถึงวันศุกร์ นักเรียนไปโรงเรียนด้วย", "กันทุกวันจันทร์ถึงวันศุกร์"],
        &["พนักงานต้องส่งรายงานประจำ", "สัปดาห์ก่อนเวลาห้าโมงเย็น"],
        &["พนักงานต้องส่งรายงานประจำสัปดาห์ก่อนเวลาห้าโมงเย็น พนักงานต้องส่ง", "รายงานประจำสัปดาห์ก่อนเวลาห้าโมงเย็น"],
        &["อากาศร้อนมากในฤดูร้อน ควร", "ดื่มน้ำบ่อยๆและพักผ่อนให้", "เพียงพอ"],
        &["อากาศร้อนมากในฤดูร้อน ควรดื่มน้ำบ่อยๆและพักผ่อนให้เพียงพอ อากาศร้อน", "มากในฤดูร้อน ควรดื่มน้ำบ่อยๆและพักผ่อนให้เพียงพอ"],
    ];
    assert_eq!(all, expected);
}

/// Vowel signs and tone marks sit where the font's anchors (GPOS) put them: over another mark, or
/// clear of a tall consonant. JasperReports' PDF does not place them (fixture 111), so the offsets,
/// in thousandths of an em, were measured in Java: `Font.layoutGlyphVector`, which shapes with
/// HarfBuzz, gives these for the same fonts.
#[test]
fn marks_sit_where_the_font_puts_them() {
    let offsets = |font: &str, data: Option<Vec<u8>>, word: &str| -> Vec<(i32, i32)> {
        let mut r = Renderer::new();
        if let Some(data) = data {
            r.register_font(font, false, false, data).unwrap();
        }
        let all = lines(&mut r, &report(&text(0, 400, "Left", word), font));
        let glyphs = &all[0][0].shaped.as_ref().unwrap().glyphs;
        glyphs.iter().map(|g| (g.dx.round() as i32, g.dy.round() as i32)).collect()
    };
    // Lao, in the bundled DejaVu Sans: a vowel sign, higher over the tall ຝ, and a tone mark.
    assert_eq!(offsets("DejaVu Sans", None, "ທີ"), [(0, 0), (0, 11)]);
    assert_eq!(offsets("DejaVu Sans", None, "ຝີ"), [(0, 0), (0, 89)]);
    assert_eq!(offsets("DejaVu Sans", None, "ປູ່"), [(0, 0), (0, 0), (0, 117)]);
    let Some(font) = free_serif() else {
        eprintln!("FreeSerif is not installed: skipped");
        return;
    };
    // Those of FreeSerif 0412.4273, Ubuntu's; its release of 2012 differs by up to 5.
    let thai = |word: &str, expected: &[(i32, i32)]| {
        let got = offsets("FreeSerif", Some(font.clone()), word);
        let near = |(a, b): (&(i32, i32), &(i32, i32))| (a.0 - b.0).abs() <= 5 && (a.1 - b.1).abs() <= 5;
        assert!(got.len() == expected.len() && got.iter().zip(expected).all(near), "{word}: {got:?}, not {expected:?}");
    };
    thai("ที่", &[(0, 0), (-15, -2), (-27, 141)]);
    thai("ป่า", &[(0, 0), (-148, -105), (0, 0)]);
    thai("ปู่", &[(0, 0), (-14, 1), (-148, -105)]);
    thai("กุ้ง", &[(0, 0), (-13, 1), (1, -122), (0, 0)]);
    // The ring of ำ goes under the tone mark, though it is written after it.
    thai("น้ำ", &[(0, 0), (-20, -156), (13, 18), (0, 0)]);
}
