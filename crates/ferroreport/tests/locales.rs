//! A locale without data of its own (`fr_MC`, `pt_AO`, `de_LU`) formats with the closest one
//! but stays the report's locale, as in JasperReports: `REPORT_LOCALE`, the `Locale` getters
//! on it, the resource bundle and the PDF's language go by the tag asked for. The expected
//! texts are what JasperReports 6.20.6 fills on Java 21 with the same template and bundles.

use ferroreport::{Format, Renderer};

const TEMPLATE: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="locales" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" resourceBundle="messages" whenNoDataType="AllSectionsNoDetail">
  <title><band height="80">
    <textField><reportElement x="0" y="0" width="555" height="20"/><textFieldExpression><![CDATA[$R{greeting} + "|" + $R{lang} + "|" + $R{base}]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="20" width="555" height="20"/><textFieldExpression><![CDATA[String.valueOf($P{REPORT_LOCALE})]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="40" width="555" height="20"/><textFieldExpression><![CDATA[$P{REPORT_LOCALE}.getDisplayName($P{REPORT_LOCALE}) + "|" + $P{REPORT_LOCALE}.getCountry() + "|" + $P{REPORT_LOCALE}.getDisplayCountry($P{REPORT_LOCALE})]]></textFieldExpression></textField>
    <textField pattern="#,##0.00 ¤"><reportElement x="0" y="60" width="555" height="20"/><textFieldExpression><![CDATA[new java.math.BigDecimal("-1234567.5")]]></textFieldExpression></textField>
  </band></title>
</jasperReport>"##;

/// A renderer for `tag` with the bundles `messages`, `messages_fr`, `messages_fr_FR`,
/// `messages_fr_MC` and `messages_de`.
fn renderer(tag: &str) -> Renderer {
    Renderer::new()
        .locale(tag)
        .resource("messages.properties", b"greeting=Hello\nbase=base\nlang=none\n".to_vec())
        .resource("messages_fr.properties", b"greeting=Bonjour\nlang=fr\n".to_vec())
        .resource("messages_fr_FR.properties", b"greeting=Bonjour France\n".to_vec())
        .resource("messages_fr_MC.properties", b"greeting=Bonjour Monaco\n".to_vec())
        .resource("messages_de.properties", b"greeting=Hallo\nlang=de\n".to_vec())
}

fn lines(renderer: Renderer, params: serde_json::Value) -> Vec<String> {
    template_lines(TEMPLATE, renderer, params)
}

fn template_lines(template: &str, mut renderer: Renderer, params: serde_json::Value) -> Vec<String> {
    let csv = renderer.render_json_as(template, &serde_json::json!([]), &params, Format::Csv).unwrap();
    String::from_utf8(csv).unwrap().lines().map(|l| l.trim_matches('"').to_string()).collect()
}

const WEEKS: &str = r#"<jasperReport name="weeks" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" whenNoDataType="AllSectionsNoDetail">
  <parameter name="week" class="net.sf.jasperreports.types.date.DateRange"><defaultValueExpression><![CDATA[DATERANGE("WEEK")]]></defaultValueExpression></parameter>
  <title><band height="60">
    <textField><reportElement x="0" y="0" width="555" height="20"/><textFieldExpression><![CDATA[DATEFORMAT($P{week}.getStart(), "yyyy-MM-dd HH:mm:ss.SSS") + " / " + DATEFORMAT($P{week}.getEnd(), "yyyy-MM-dd HH:mm:ss.SSS")]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="20" width="555" height="20"/><textFieldExpression><![CDATA[DATEFORMAT(DateTimeFunctions.DATERANGE("WEEK-1").getStart(), "yyyy-MM-dd")]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="40" width="555" height="20"/><textFieldExpression><![CDATA[DATEFORMAT(DATERANGE("WEEK+1").getEnd(), "yyyy-MM-dd HH:mm:ss.SSS")]]></textFieldExpression></textField>
  </band></title>
</jasperReport>"#;

/// Week starts from Calendar.getFirstDayOfWeek() on Java 21, independently of the locale
/// whose number/date data is borrowed. Includes Friday/Saturday and Java's unknown-region rule.
#[test]
fn weekly_ranges_follow_the_requested_region() {
    let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 23).unwrap().and_hms_opt(12, 0, 0).unwrap();
    for (tag, start) in [
        ("en_FR", 23),
        ("pt_AO", 23),
        ("ja_DE", 23),
        ("es_FR", 23),
        ("fr_US", 22),
        ("de_US", 22),
        ("it_US", 22),
        ("en_US", 22),
        ("fr_AE", 21),
        ("ja_MV", 20),
        ("en_001", 23),
        ("es_419", 23),
        ("ja_XX", 23),
        ("pt_999", 23),
        ("en", 22),
        ("fr", 22),
        ("invalid", 22),
    ] {
        for alias in [tag.to_string(), tag.to_lowercase().replace('_', "-")] {
            let got = template_lines(WEEKS, Renderer::new().locale(&alias).now(now), serde_json::json!({}));
            assert_eq!(got[0], format!("2026-11-{start} 00:00:00.000 / 2026-11-{} 23:59:59.999", start + 6), "{alias}");
            assert_eq!(got[1], format!("2026-11-{}", start - 7), "{alias}");
            let end = chrono::NaiveDate::from_ymd_opt(2026, 11, start).unwrap() + chrono::Duration::days(13);
            assert_eq!(got[2], format!("{end} 23:59:59.999"), "{alias}");
        }
    }
}

#[test]
fn the_report_locale_parameter_picks_the_week_start() {
    let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 23).unwrap().and_hms_opt(12, 0, 0).unwrap();
    for (tag, start) in [("en_FR", 23), ("fr_US", 22), ("ja_MV", 20)] {
        let got = template_lines(WEEKS, Renderer::new().locale("en_US").now(now), serde_json::json!({"REPORT_LOCALE": tag}));
        assert!(got[0].starts_with(&format!("2026-11-{start} 00:00:00.000")), "{tag}: {got:?}");
    }
}

#[test]
fn regional_weeks_cross_year_and_leap_day_boundaries() {
    for (today, tag, expected) in [
        ("2027-01-03", "en_FR", "2026-12-28 / 2027-01-03"),
        ("2027-01-03", "fr_US", "2027-01-03 / 2027-01-09"),
        ("2027-01-03", "ja_MV", "2027-01-01 / 2027-01-07"),
        ("2027-01-03", "fr_AE", "2027-01-02 / 2027-01-08"),
        ("2024-03-01", "en_FR", "2024-02-26 / 2024-03-03"),
        ("2024-03-01", "fr_US", "2024-02-25 / 2024-03-02"),
        ("2024-03-01", "ja_MV", "2024-03-01 / 2024-03-07"),
        ("2024-03-01", "fr_AE", "2024-02-24 / 2024-03-01"),
    ] {
        let now = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d").unwrap().and_hms_opt(0, 0, 0).unwrap();
        let template = WEEKS.replace("yyyy-MM-dd HH:mm:ss.SSS", "yyyy-MM-dd");
        let got = template_lines(&template, Renderer::new().locale(tag).now(now), serde_json::json!({}));
        assert_eq!(got[0], expected, "{today}, {tag}");
    }
}

#[test]
fn nested_reports_keep_the_region_when_refilled_on_later_pages() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/73-page-reset-totals");
    let week = r#"DATEFORMAT(DATERANGE("WEEK").getStart(), "yyyy-MM-dd")"#;
    let template = std::fs::read_to_string(dir.join("report.jrxml")).unwrap().replace("$F{name}", week);
    let subreport = std::fs::read_to_string(dir.join("lines.jrxml")).unwrap().replace("$F{name}", week);
    let data: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("data.json")).unwrap()).unwrap();
    let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 23).unwrap().and_hms_opt(12, 0, 0).unwrap();
    for (override_locale, start) in [(false, "2026-11-23"), (true, "2026-11-22")] {
        let template = if override_locale {
            template
                .replace("<datasetRun subDataset=\"items\">", "<datasetRun subDataset=\"items\"><datasetParameter name=\"REPORT_LOCALE\"><datasetParameterExpression>\"fr_US\"</datasetParameterExpression></datasetParameter>")
                .replace("<subreportExpression>", "<subreportParameter name=\"REPORT_LOCALE\"><subreportParameterExpression>\"fr_US\"</subreportParameterExpression></subreportParameter><subreportExpression>")
        } else {
            template.clone()
        };
        let mut renderer = Renderer::new().locale("en_FR").now(now).resource("lines.jrxml", subreport.as_bytes());
        let report = renderer.parse(&template).unwrap();
        let records = ferroreport::data::records_from_json(&report, &data).unwrap();
        let doc = renderer.fill(&report, &records, Default::default()).unwrap();
        assert_eq!(doc.pages.len(), 4);
        let csv = String::from_utf8(renderer.export(&doc, Format::Csv).unwrap()).unwrap();
        assert_eq!(csv.matches(start).count(), 60, "override={override_locale}: {csv}");
    }
}

/// An amount with `¤`, a number, 5 September 2026 14:07:09 with a pattern, without one (the
/// short date and time) and with `h:mm a`, and `TIME(10, 30, 15)` without a pattern.
const FORMATS: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="formats" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" whenNoDataType="AllSectionsNoDetail">
  <title><band height="120">
    <textField pattern="#,##0.00 ¤"><reportElement x="0" y="0" width="555" height="20"/><textFieldExpression><![CDATA[new java.math.BigDecimal("-1234567.5")]]></textFieldExpression></textField>
    <textField pattern="#,##0.00"><reportElement x="0" y="20" width="555" height="20"/><textFieldExpression><![CDATA[new java.math.BigDecimal("-1234567.5")]]></textFieldExpression></textField>
    <textField pattern="EEE d MMM yyyy"><reportElement x="0" y="40" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1788617229000L)]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="60" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1788617229000L)]]></textFieldExpression></textField>
    <textField pattern="h:mm a"><reportElement x="0" y="80" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1788617229000L)]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="100" width="555" height="20"/><textFieldExpression><![CDATA[TIME(10, 30, 15)]]></textFieldExpression></textField>
  </band></title>
</jasperReport>"##;

/// Checks `FORMATS` filled for each tag against what JasperReports 6.20.6 fills on Java 21.0.13.
fn assert_formats(cases: &[(&str, [&str; 6])]) {
    let mut wrong = Vec::new();
    for (tag, expected) in cases {
        let got = template_lines(FORMATS, Renderer::new().locale(tag), serde_json::json!({}));
        if got != expected {
            wrong.push(format!("{tag}: JasperReports {expected:?}, ferroreport {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn locale_parameter_overrides_renderer_for_each_fill() {
    let mut renderer = Renderer::new().locale("fr_FR");
    let data = serde_json::json!([]);
    let no_params = serde_json::json!({});
    let default = renderer.render_json_as(FORMATS, &data, &no_params, Format::Csv).unwrap();
    for tag in ["es_DO", "de_DE", "fr_MC", "zh-HK", "ja_US", "invalid"] {
        let expected = Renderer::new().locale(tag).render_json_as(FORMATS, &data, &no_params, Format::Csv).unwrap();
        let params = serde_json::json!({"REPORT_LOCALE": tag});
        let actual = renderer.render_json_as(FORMATS, &data, &params, Format::Csv).unwrap();
        assert_eq!(String::from_utf8(actual).unwrap(), String::from_utf8(expected).unwrap(), "{tag}");
        assert_eq!(renderer.render_json_as(FORMATS, &data, &no_params, Format::Csv).unwrap(), default);
    }
    for value in [serde_json::Value::Null, serde_json::json!(42)] {
        let params = serde_json::json!({"REPORT_LOCALE": value});
        assert_eq!(renderer.render_json_as(FORMATS, &data, &params, Format::Csv).unwrap(), default);
    }
}

#[test]
fn locale_parameter_formats_streamed_and_replayed_documents() {
    let report = ferroreport::parse(FORMATS).unwrap();
    let params = std::collections::HashMap::from([("REPORT_LOCALE".into(), ferroreport::Value::str("es_DO"))]);
    for format in [Format::Csv, Format::Pdf, Format::Xlsx, Format::Ods, Format::Odt] {
        let mut reference = Renderer::new().locale("es_DO");
        let document = reference.fill(&report, &[], Default::default()).unwrap();
        let expected = reference.export(&document, format).unwrap();
        let mut renderer = Renderer::new();
        let document = renderer.fill(&report, &[], params.clone()).unwrap();
        assert_eq!(renderer.export(&document, format).unwrap(), expected, "{format:?}: fill");
        let mut out = Vec::new();
        renderer.render_to(&report, Box::new(std::iter::empty()), params.clone(), format, &mut out).unwrap();
        assert_eq!(out, expected, "{format:?}: render_to");
        out.clear();
        let mut rows = || Ok(Box::new(std::iter::empty()) as ferroreport::RowIter<'_>);
        renderer.render_rows_to(&report, &mut rows, params.clone(), format, &mut out).unwrap();
        assert_eq!(out, expected, "{format:?}: render_rows_to");
    }
}

#[test]
fn nested_reports_format_with_their_locale_when_refilled() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/73-page-reset-totals");
    let expression = r#"msg("{0,number,0.00}", 1.5)"#;
    let template = std::fs::read_to_string(dir.join("report.jrxml")).unwrap().replace("$F{name}", expression);
    let subreport = std::fs::read_to_string(dir.join("lines.jrxml")).unwrap().replace("$F{name}", expression);
    let data: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("data.json")).unwrap()).unwrap();
    for (override_locale, expected) in [(false, "1,50"), (true, "1.50")] {
        let template = if override_locale {
            template
                .replace("<datasetRun subDataset=\"items\">", "<datasetRun subDataset=\"items\"><datasetParameter name=\"REPORT_LOCALE\"><datasetParameterExpression>\"en_US\"</datasetParameterExpression></datasetParameter>")
                .replace("<subreportExpression>", "<subreportParameter name=\"REPORT_LOCALE\"><subreportParameterExpression>\"en_US\"</subreportParameterExpression></subreportParameter><subreportExpression>")
        } else {
            template.clone()
        };
        let mut renderer = Renderer::new().resource("lines.jrxml", subreport.as_bytes());
        let report = renderer.parse(&template).unwrap();
        let records = ferroreport::data::records_from_json(&report, &data).unwrap();
        let params = std::collections::HashMap::from([("REPORT_LOCALE".into(), ferroreport::Value::str("de_DE"))]);
        let doc = renderer.fill(&report, &records, params).unwrap();
        assert_eq!(doc.pages.len(), 4);
        let csv = String::from_utf8(renderer.export(&doc, Format::Csv).unwrap()).unwrap();
        assert_eq!(csv.matches(expected).count(), 60, "override={override_locale}: {csv}");
    }
}

#[test]
fn book_parts_inherit_and_override_the_formatting_locale() {
    let template = r#"<jasperReport name="book" sectionType="Part" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
      <detail><part><p:subreportPart xmlns:p="http://jasperreports.sourceforge.net/jasperreports/parts">
        <subreportExpression>"formats.jasper"</subreportExpression>
      </p:subreportPart></part></detail>
    </jasperReport>"#;
    for (override_locale, tag) in [(false, "es_DO"), (true, "de_DE")] {
        let template = if override_locale {
            template.replace("<subreportExpression>", "<subreportParameter name=\"REPORT_LOCALE\"><subreportParameterExpression>\"de_DE\"</subreportParameterExpression></subreportParameter><subreportExpression>")
        } else {
            template.to_string()
        };
        let mut renderer = Renderer::new().resource("formats.jrxml", FORMATS.as_bytes());
        let got = renderer
            .render_json_as(&template, &serde_json::json!([{}]), &serde_json::json!({"REPORT_LOCALE": "es_DO"}), Format::Csv)
            .unwrap();
        let expected = Renderer::new()
            .locale(tag)
            .render_json_as(FORMATS, &serde_json::json!([]), &serde_json::json!({}), Format::Csv)
            .unwrap();
        assert_eq!(String::from_utf8(got).unwrap(), String::from_utf8(expected).unwrap(), "override={override_locale}");
    }
}

/// Portuguese tags Java has no data for (`pt_US`, `pt_ES`, `pt_XX`) are written with `pt`'s
/// data, Brazil's; only the regions whose CLDR data is Portugal's take pt_PT's, and Macao its
/// 12-hour clock (#182).
#[test]
fn portuguese_regions_are_javas() {
    assert_formats(&[
        ("pt", ["-1.234.567,50 \u{A4}", "-1.234.567,50", "sáb. 5 set. 2026", "05/09/2026 14:07", "2:07 PM", "10:30:15 UTC"]),
        ("pt_BR", ["-1.234.567,50 R$", "-1.234.567,50", "sáb. 5 set. 2026", "05/09/2026 14:07", "2:07 PM", "10:30:15 UTC"]),
        ("pt_US", ["-1.234.567,50 US$", "-1.234.567,50", "sáb. 5 set. 2026", "05/09/2026 14:07", "2:07 PM", "10:30:15 UTC"]),
        ("pt_ES", ["-1.234.567,50 \u{20AC}", "-1.234.567,50", "sáb. 5 set. 2026", "05/09/2026 14:07", "2:07 PM", "10:30:15 UTC"]),
        ("pt_JP", ["-1.234.567,50 JP\u{A5}", "-1.234.567,50", "sáb. 5 set. 2026", "05/09/2026 14:07", "2:07 PM", "10:30:15 UTC"]),
        ("pt_XX", ["-1.234.567,50 \u{A4}", "-1.234.567,50", "sáb. 5 set. 2026", "05/09/2026 14:07", "2:07 PM", "10:30:15 UTC"]),
        (
            "pt_PT",
            [
                "-1\u{A0}234\u{A0}567,50 \u{20AC}",
                "-1\u{A0}234\u{A0}567,50",
                "sábado 5 set. 2026",
                "05/09/26, 14:07",
                "2:07 da tarde",
                "10:30:15 UTC",
            ],
        ),
        (
            "pt_AO",
            [
                "-1\u{A0}234\u{A0}567,50 Kz",
                "-1\u{A0}234\u{A0}567,50",
                "sábado 5 set. 2026",
                "05/09/26, 14:07",
                "2:07 da tarde",
                "10:30:15 UTC",
            ],
        ),
        (
            "pt_CH",
            [
                "-1\u{A0}234\u{A0}567,50 CHF",
                "-1\u{A0}234\u{A0}567,50",
                "sábado 5 set. 2026",
                "05/09/26, 14:07",
                "2:07 da tarde",
                "10:30:15 UTC",
            ],
        ),
        (
            "pt_FR",
            [
                "-1\u{A0}234\u{A0}567,50 \u{20AC}",
                "-1\u{A0}234\u{A0}567,50",
                "sábado 5 set. 2026",
                "05/09/26, 14:07",
                "2:07 da tarde",
                "10:30:15 UTC",
            ],
        ),
        (
            "pt_MZ",
            [
                "-1\u{A0}234\u{A0}567,50 MTn",
                "-1\u{A0}234\u{A0}567,50",
                "sábado 5 set. 2026",
                "05/09/26, 14:07",
                "2:07 da tarde",
                "10:30:15 UTC",
            ],
        ),
        (
            "pt_MO",
            [
                "-1\u{A0}234\u{A0}567,50 MOP$",
                "-1\u{A0}234\u{A0}567,50",
                "sábado 5 set. 2026",
                "05/09/26, 2:07\u{202F}da tarde",
                "2:07 da tarde",
                "10:30:15\u{202F}da manhã UTC",
            ],
        ),
    ]);
}

#[test]
fn a_fallback_locale_keeps_its_own_tag_and_bundle() {
    let euros = "-1\u{202F}234\u{202F}567,50 \u{20AC}";
    for (tag, expected) in [
        ("fr_MC", ["Bonjour Monaco|fr|base", "fr_MC", "français (Monaco)|MC|Monaco", euros]),
        ("fr-MC", ["Bonjour Monaco|fr|base", "fr_MC", "français (Monaco)|MC|Monaco", euros]),
        ("fr_FR", ["Bonjour France|fr|base", "fr_FR", "français (France)|FR|France", euros]),
        ("fr_RE", ["Bonjour|fr|base", "fr_RE", "français (La Réunion)|RE|La Réunion", euros]),
        ("de_LU", ["Hallo|de|base", "de_LU", "Deutsch (Luxemburg)|LU|Luxemburg", "-1.234.567,50 \u{20AC}"]),
    ] {
        assert_eq!(lines(renderer(tag), serde_json::json!({})), expected, "{tag}");
    }
    // No `messages_pt`: the base bundle. The other names come out as in Java too, whether the
    // tag has data of its own (ja_JP) or is written with another locale's.
    for (tag, bundle, name) in [
        ("pt_AO", "Hello|none|base", "português (Angola)|AO|Angola"),
        ("it_SM", "Hello|none|base", "italiano (San Marino)|SM|San Marino"),
        ("es_XX", "Hello|none|base", "español (XX)|XX|XX"),
        ("ja_JP", "Hello|none|base", "日本語 (日本)|JP|日本"),
    ] {
        let got = lines(renderer(tag), serde_json::json!({}));
        assert_eq!(got[..3], [bundle, tag, name], "{tag}");
    }
}

/// A tag written with another locale's data keeps its own region's currency sign, or `¤` when
/// Java has none for it: `#,##0.00 ¤` as JasperReports 6.20.6 fills it on Java 21.0.13.
#[test]
fn a_fallback_locale_keeps_its_own_currency() {
    for (tag, amount) in [
        ("pt_AO", "-1\u{A0}234\u{A0}567,50 Kz"),
        ("pt_MZ", "-1\u{A0}234\u{A0}567,50 MTn"),
        // The Cape Verdean escudo's sign is a zero-width space (U+200B) in Java.
        ("pt_CV", "-1\u{A0}234\u{A0}567,50 \u{200B}"),
        ("ja_JP", "-1,234,567.50 \u{FFE5}"),
        ("en_GB", "-1,234,567.50 \u{A3}"),
        ("es_JP", "-1.234.567,50 JPY"),
        ("en", "-1,234,567.50 \u{A4}"),
        ("es_XX", "-1.234.567,50 \u{A4}"),
        ("fr_MC", "-1\u{202F}234\u{202F}567,50 \u{20AC}"),
        ("de_LU", "-1.234.567,50 \u{20AC}"),
        ("it_SM", "-1.234.567,50 \u{20AC}"),
    ] {
        assert_eq!(lines(renderer(tag), serde_json::json!({}))[3], amount, "{tag}");
    }
}

/// `REPORT_LOCALE` given as a parameter picks the bundle, as in JasperReports.
#[test]
fn the_report_locale_parameter_picks_the_bundle() {
    let got = lines(renderer("en_US"), serde_json::json!({"REPORT_LOCALE": "fr_MC"}));
    assert_eq!(got[..2], ["Bonjour Monaco|fr|base", "fr_MC"]);
}

/// A tagged PDF is in the language asked for.
#[test]
fn a_tagged_pdf_is_in_the_language_asked_for() {
    for (tag, lang) in
        [("fr_MC", "/Lang (fr-MC)"), ("ja_JP", "/Lang (ja-JP)"), ("es", "/Lang (es)"), ("xx-yy-zz", "/Lang (en-US)")]
    {
        let pdf = renderer(tag).tagged(true).render_json(TEMPLATE, &serde_json::json!([]), &serde_json::json!({})).unwrap();
        assert!(pdf.windows(lang.len()).any(|w| w == lang.as_bytes()), "{tag}: {lang}");
    }
}

/// English regions are written with Java's data for each: separators and grouping (en_DE, en_CH,
/// en_SE...), the short month names (`Sept`), am/pm, the short date and time and `TIME()`; a
/// region Java has no English data for (en_FR) with en_US's (#183).
#[test]
fn english_regions_are_javas() {
    assert_formats(&[
        (
            "en_US",
            ["-1,234,567.50 $", "-1,234,567.50", "Sat 5 Sep 2026", "9/5/26, 2:07\u{202F}PM", "2:07 PM", "10:30:15\u{202F}AM UTC"],
        ),
        (
            "en",
            [
                "-1,234,567.50 \u{A4}",
                "-1,234,567.50",
                "Sat 5 Sep 2026",
                "9/5/26, 2:07\u{202F}PM",
                "2:07 PM",
                "10:30:15\u{202F}AM UTC",
            ],
        ),
        (
            "en_FR",
            [
                "-1,234,567.50 \u{20AC}",
                "-1,234,567.50",
                "Sat 5 Sep 2026",
                "9/5/26, 2:07\u{202F}PM",
                "2:07 PM",
                "10:30:15\u{202F}AM UTC",
            ],
        ),
        ("en_DE", ["-1.234.567,50 \u{20AC}", "-1.234.567,50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 pm", "10:30:15 UTC"]),
        ("en_AT", ["-1.234.567,50 \u{20AC}", "-1.234.567,50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 pm", "10:30:15 UTC"]),
        ("en_NL", ["-1.234.567,50 \u{20AC}", "-1.234.567,50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 pm", "10:30:15 UTC"]),
        (
            "en_CH",
            [
                "-1\u{2019}234\u{2019}567.50 CHF",
                "-1\u{2019}234\u{2019}567.50",
                "Sat 5 Sept 2026",
                "05.09.2026, 14:07",
                "2:07 pm",
                "10:30:15 UTC",
            ],
        ),
        (
            "en_FI",
            [
                "-1\u{A0}234\u{A0}567,50 \u{20AC}",
                "-1\u{A0}234\u{A0}567,50",
                "Sat 5 Sept 2026",
                "05/09/2026, 14.07",
                "2:07 pm",
                "10.30.15 UTC",
            ],
        ),
        (
            "en_SE",
            [
                "-1\u{A0}234\u{A0}567,50 kr",
                "-1\u{A0}234\u{A0}567,50",
                "Sat 5 Sept 2026",
                "2026-09-05, 14:07",
                "2:07 pm",
                "10:30:15 UTC",
            ],
        ),
        (
            "en_ZA",
            [
                "-1\u{A0}234\u{A0}567,50 R",
                "-1\u{A0}234\u{A0}567,50",
                "Sat 5 Sept 2026",
                "2026/09/05, 14:07",
                "2:07 pm",
                "10:30:15 UTC",
            ],
        ),
        ("en_BE", ["-1.234.567,50 \u{20AC}", "-1.234.567,50", "Sat 5 Sept 2026", "05/09/26, 14:07", "2:07 pm", "10:30:15 UTC"]),
        ("en_DK", ["-1.234.567,50 kr.", "-1.234.567,50", "Sat 5 Sept 2026", "05/09/2026, 14.07", "2:07 pm", "10.30.15 UTC"]),
        ("en_SI", ["-1.234.567,50 \u{20AC}", "-1.234.567,50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 pm", "10:30:15 UTC"]),
        ("en_GB", ["-1,234,567.50 \u{A3}", "-1,234,567.50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 pm", "10:30:15 UTC"]),
        ("en_150", ["-1,234,567.50 \u{A4}", "-1,234,567.50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 pm", "10:30:15 UTC"]),
        (
            "en_001",
            [
                "-1,234,567.50 \u{A4}",
                "-1,234,567.50",
                "Sat 5 Sept 2026",
                "05/09/2026, 2:07\u{202F}pm",
                "2:07 pm",
                "10:30:15\u{202F}am UTC",
            ],
        ),
        (
            "en_AU",
            [
                "-1,234,567.50 $",
                "-1,234,567.50",
                "Sat 5 Sept 2026",
                "5/9/26, 2:07\u{202F}pm",
                "2:07 pm",
                "10:30:15\u{202F}am UTC",
            ],
        ),
        (
            "en_CA",
            [
                "-1,234,567.50 $",
                "-1,234,567.50",
                "Sat 5 Sep 2026",
                "2026-09-05, 2:07\u{202F}p.m.",
                "2:07 p.m.",
                "10:30:15\u{202F}a.m. UTC",
            ],
        ),
        (
            "en_IE",
            ["-1,234,567.50 \u{20AC}", "-1,234,567.50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 p.m.", "10:30:15 UTC"],
        ),
        (
            "en_IN",
            [
                "-1,234,567.50 \u{20B9}",
                "-1,234,567.50",
                "Sat 5 Sept 2026",
                "05/09/26, 2:07\u{202F}pm",
                "2:07 pm",
                "10:30:15\u{202F}am UTC",
            ],
        ),
        (
            "en_NZ",
            [
                "-1,234,567.50 $",
                "-1,234,567.50",
                "Sat 5 Sept 2026",
                "5/09/26, 2:07\u{202F}pm",
                "2:07 pm",
                "10:30:15\u{202F}am UTC",
            ],
        ),
        (
            "en_SG",
            [
                "-1,234,567.50 $",
                "-1,234,567.50",
                "Sat 5 Sept 2026",
                "5/9/26, 2:07\u{202F}pm",
                "2:07 pm",
                "10:30:15\u{202F}am UTC",
            ],
        ),
    ]);
}

/// Japanese, with Java's month and day names, 午前/午後, short date and time and `TIME()`, and
/// British English with `Sept` and a 24-hour clock (#190).
#[test]
fn japanese_and_british_are_javas() {
    assert_formats(&[
        ("ja", ["-1,234,567.50 \u{A4}", "-1,234,567.50", "土 5 9月 2026", "2026/09/05 14:07", "2:07 午後", "10:30:15 UTC"]),
        ("ja_JP", ["-1,234,567.50 \u{FFE5}", "-1,234,567.50", "土 5 9月 2026", "2026/09/05 14:07", "2:07 午後", "10:30:15 UTC"]),
        ("ja_US", ["-1,234,567.50 $", "-1,234,567.50", "土 5 9月 2026", "2026/09/05 14:07", "2:07 午後", "10:30:15 UTC"]),
        ("ja_DE", ["-1,234,567.50 \u{20AC}", "-1,234,567.50", "土 5 9月 2026", "2026/09/05 14:07", "2:07 午後", "10:30:15 UTC"]),
        ("en_GB", ["-1,234,567.50 \u{A3}", "-1,234,567.50", "Sat 5 Sept 2026", "05/09/2026, 14:07", "2:07 pm", "10:30:15 UTC"]),
    ]);
}

/// Thai: th_TH counts the years of a date in the Buddhist era, 543 ahead; the other Thai tags do
/// not. The baht sign is th_TH's; the others take their country's.
#[test]
fn thai_is_javas() {
    let time = "10 นาฬิกา 30 นาที 15 วินาที UTC";
    assert_formats(&[
        ("th_TH", ["-1,234,567.50 ฿", "-1,234,567.50", "ส. 5 ก.ย. 2569", "5/9/69 14:07", "2:07 หลังเที่ยง", time]),
        ("th", ["-1,234,567.50 ¤", "-1,234,567.50", "ส. 5 ก.ย. 2026", "5/9/26 14:07", "2:07 หลังเที่ยง", time]),
        ("th_LA", ["-1,234,567.50 LAK", "-1,234,567.50", "ส. 5 ก.ย. 2026", "5/9/26 14:07", "2:07 หลังเที่ยง", time]),
        ("th_US", ["-1,234,567.50 US$", "-1,234,567.50", "ส. 5 ก.ย. 2026", "5/9/26 14:07", "2:07 หลังเที่ยง", time]),
    ]);
}

/// Which years are Buddhist in a th_TH report is what JasperReports 6.20.6 does on Java 21: those
/// of the text fields, `SimpleDateFormat`, `msg()` and `YEAR()`, which go by the locale's calendar.
/// `DATEFORMAT()` writes Thai names with the Gregorian year and era, and the functions that count
/// days go by the date alone.
#[test]
fn thai_years_are_buddhist_where_jasperreports_counts_them_so() {
    let date = "new java.util.Date(1798553229000L)";
    let field = |i: usize, pattern: &str, expression: &str| {
        format!(
            r#"<textField{pattern}><reportElement x="0" y="{}" width="555" height="20"/><textFieldExpression><![CDATA[{}]]></textFieldExpression></textField>"#,
            i * 20,
            expression.replace("DAY_", date)
        )
    };
    let cases = [
        (r#" pattern="d MMMM yyyy""#, "DAY_", "29 ธันวาคม 2569", "29 ธันวาคม 2026"),
        (r#" pattern="d MMM yyyy""#, "DATE(2026, 12, 29)", "29 ธ.ค. 2569", "29 ธ.ค. 2026"),
        (r#" pattern="d MMM yyyy""#, "EDATE(DAY_, 1)", "29 ม.ค. 2570", "29 ม.ค. 2027"),
        (r#" pattern="d MMM yyyy""#, "DATERANGE(\"2026-12-29\").getStart()", "29 ธ.ค. 2569", "29 ธ.ค. 2026"),
        ("", "new java.text.SimpleDateFormat(\"d MMMM yyyy\", $P{REPORT_LOCALE}).format(DAY_)", "29 ธันวาคม 2569", "29 ธันวาคม 2026"),
        ("", "msg(\"{0,date,d MMMM yyyy}\", DAY_)", "29 ธันวาคม 2569", "29 ธันวาคม 2026"),
        ("", "YEAR(DAY_)", "2569", "2026"),
        ("", "YEAR(DATE(2024, 2, 29)) + \"|\" + ISLEAPYEAR(DATE(2024, 2, 29))", "2567|true", "2024|true"),
        ("", "DATEFORMAT(DAY_, \"EEEE d MMMM yyyy\")", "วันอังคาร 29 ธันวาคม 2026", "วันอังคาร 29 ธันวาคม 2026"),
        ("", "DATEFORMAT(DAY_, \"G\")", "ค.ศ.", "ค.ศ."),
        ("", "TIME(14, 7, 9, \"h.mm a\")", "2.07 หลังเที่ยง", "2.07 หลังเที่ยง"),
        (
            "",
            "MONTH(DAY_) + \"|\" + DAY(DAY_) + \"|\" + WEEKNUM(DAY_) + \"|\" + WEEKSINYEAR(DAY_) + \"|\" + DAYSINYEAR(DAY_) + \"|\" + ISLEAPYEAR(DAY_)",
            "12|29|52|53|365|false",
            "12|29|52|53|365|false",
        ),
        ("", "\"\" + DAY_", "Tue Dec 29 14:07:09 UTC 2026", "Tue Dec 29 14:07:09 UTC 2026"),
        ("", "DATEVALUE(DAY_)", "1798553229000", "1798553229000"),
        ("", "$P{REPORT_LOCALE}.getDisplayName($P{REPORT_LOCALE})", "ไทย (ไทย)", "ไทย"),
    ];
    let fields: String = cases.iter().enumerate().map(|(i, (pattern, expression, ..))| field(i, pattern, expression)).collect();
    let template = format!(
        r#"<jasperReport name="years" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" whenNoDataType="AllSectionsNoDetail"><title><band height="300">{fields}</band></title></jasperReport>"#
    );
    let th_th: Vec<_> = cases.iter().map(|c| c.2).collect();
    let th: Vec<_> = cases.iter().map(|c| c.3).collect();
    assert_eq!(template_lines(&template, Renderer::new().locale("th_TH"), serde_json::json!({})), th_th);
    assert_eq!(template_lines(&template, Renderer::new().locale("th"), serde_json::json!({})), th);
}

/// JasperReports labels a time axis with Buddhist years in a th_TH report too: `2569-01` to
/// `2569-06`. The labels are drawn as shapes, so the page is compared with the en_US one of the
/// same months 543 years later.
#[test]
fn a_time_axis_has_the_locales_years() {
    let template = r#"<jasperReport name="axis" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20">
  <field name="d" class="java.util.Date"/><field name="v" class="java.lang.Double"/>
  <summary><band height="180"><timeSeriesChart>
    <chart isShowLegend="false" evaluationTime="Report"><reportElement x="0" y="0" width="555" height="180"/></chart>
    <timeSeriesDataset timePeriod="Month"><timeSeries><seriesExpression><![CDATA["s"]]></seriesExpression><timePeriodExpression><![CDATA[$F{d}]]></timePeriodExpression><valueExpression><![CDATA[$F{v}]]></valueExpression></timeSeries></timeSeriesDataset>
    <timeSeriesPlot><plot/><timeAxisFormat><axisFormat tickLabelMask="yyyy-MM"/></timeAxisFormat></timeSeriesPlot>
  </timeSeriesChart></band></summary>
</jasperReport>"#;
    let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap().and_hms_opt(12, 0, 0).unwrap();
    let page = |tag: &str, year: i32| {
        let rows: Vec<_> = (1..=6).map(|m| serde_json::json!({"d": format!("{year}-{m:02}-01"), "v": m * 3})).collect();
        let mut renderer = Renderer::new().locale(tag).now(now);
        renderer.render_json_as(template, &serde_json::json!(rows), &serde_json::json!({}), Format::Pdf).unwrap()
    };
    assert!(page("th_TH", 2026) == page("en_US", 2569));
    assert!(page("th", 2026) == page("en_US", 2026));
    assert!(page("th", 2026) != page("th_TH", 2026));
}

#[test]
fn era_names_reach_report_fields_and_expressions() {
    const ERAS: &str = r#"<jasperReport name="eras" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" whenNoDataType="AllSectionsNoDetail">
  <title><band height="80">
    <textField pattern="G yyyy-MM-dd"><reportElement x="0" y="0" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1788617229000L)]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="20" width="555" height="20"/><textFieldExpression><![CDATA[DATEFORMAT(new java.util.Date(1788617229000L), "GG yyyy-MM-dd")]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="40" width="555" height="20"/><textFieldExpression><![CDATA[new java.text.SimpleDateFormat("GGGG yyyy-MM-dd").format(new java.util.Date(1788617229000L))]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="60" width="555" height="20"/><textFieldExpression><![CDATA[msg("{0,date,GGGGG yyyy-MM-dd}", new java.util.Date(1788617229000L))]]></textFieldExpression></textField>
  </band></title>
</jasperReport>"#;
    // SimpleDateFormat on Java 21.0.2 (CLDR) for the same timestamp and patterns.
    for (tag, era) in [("ja_JP", "西暦"), ("es_PH", "d. C."), ("es_MX", "d.C."), ("de_LI", "n. Chr."), ("fr_MC", "ap. J.-C.")] {
        let expected = vec![format!("{era} 2026-09-05"); 4];
        assert_eq!(template_lines(ERAS, Renderer::new().locale(tag), serde_json::json!({})), expected, "{tag}");
    }
    for (millis, era) in [(-62135769600001_i64, "紀元前"), (-62135769600000, "西暦")] {
        let template = ERAS.replace("1788617229000", &millis.to_string()).replace(" yyyy-MM-dd", "");
        assert_eq!(template_lines(&template, Renderer::new().locale("ja_JP"), serde_json::json!({})), vec![era; 4]);
    }
}

#[test]
fn the_default_locale_property() {
    use serde_json::json;

    let template = TEMPLATE.replace("<title>", r#"<property name="net.sf.jasperreports.default.locale" value="fr_MC"/><title>"#);
    let resources =
        || renderer("en_US").resource("jasperreports.properties", b"net.sf.jasperreports.default.locale=de_DE\n".to_vec());
    let english = lines(renderer("en_US"), json!({}));
    let french = lines(renderer("fr_MC"), json!({}));
    let german = lines(renderer("de_DE"), json!({}));
    assert_eq!(
        lines(Renderer::new().resource("messages.properties", b"greeting=Hello\nbase=base\nlang=none\n".to_vec()), json!({})),
        english
    );
    assert_eq!(template_lines(&template, renderer("en_US"), json!({})), french);
    assert_eq!(template_lines(&template, renderer("en_US"), json!({"REPORT_LOCALE": "de_DE"})), german);
    assert_eq!(lines(resources(), json!({})), german);
    assert_eq!(template_lines(&template, resources(), json!({})), french);
    assert_eq!(lines(resources(), json!({"REPORT_LOCALE": "fr_MC"})), french);
    // An empty template property masks the resource. Other values follow Renderer::locale.
    assert_eq!(template_lines(&template.replace("fr_MC", ""), resources(), json!({})), english);
    for tag in ["fr-mc", "invalid"] {
        assert_eq!(
            template_lines(&template.replace("fr_MC", tag), renderer("de_DE"), json!({})),
            lines(renderer(tag), json!({}))
        );
    }
}

#[test]
fn a_parameter_named_like_the_default_locale_property_is_independent() {
    use serde_json::json;

    let template = r#"<jasperReport name="locale" whenNoDataType="AllSectionsNoDetail">
      <parameter name="net.sf.jasperreports.default.locale" class="java.lang.String">
        <defaultValueExpression>"de_DE"</defaultValueExpression>
      </parameter>
      <title><band height="20">
        <textField><reportElement x="0" y="0" width="300" height="20"/>
          <textFieldExpression>$P{REPORT_LOCALE} + "|" + $P{net.sf.jasperreports.default.locale}</textFieldExpression>
        </textField>
      </band></title>
    </jasperReport>"#;
    let property = r#"<property name="net.sf.jasperreports.default.locale" value="fr_FR"/>"#;
    let both = template.replace("<parameter ", &format!("{property}<parameter "));
    assert_eq!(template_lines(template, Renderer::new(), json!({})), ["en_US|de_DE"]);
    assert_eq!(template_lines(&both, Renderer::new(), json!({})), ["fr_FR|de_DE"]);
    assert_eq!(template_lines(&both, Renderer::new(), json!({"REPORT_LOCALE": "es_DO"})), ["es_DO|de_DE"]);
    let no_default = both.replace(r#"<defaultValueExpression>"de_DE"</defaultValueExpression>"#, "");
    let params = json!({"net.sf.jasperreports.default.locale": "user"});
    assert_eq!(template_lines(&no_default, Renderer::new(), params), ["fr_FR|user"]);

    for source in [template, &both, &no_default] {
        let report = ferroreport::parse(source).unwrap();
        assert_eq!(report.input_parameter_names().collect::<Vec<_>>(), ["net.sf.jasperreports.default.locale"]);
    }
}

#[test]
fn a_template_cannot_declare_the_hidden_locale_parameter() {
    for nul in ["\0", "&#0;", "&#x0;"] {
        let template = format!(r#"<jasperReport name="test"><parameter name="{nul}defaultLocale"/></jasperReport>"#);
        assert!(ferroreport::parse(&template).is_err());
    }
}

/// What each expression prints in a report of locale `tag`. The parameter `loc` is the locale
/// es_ES, `posix` one with a variant and `none` null; 1798553229000 is 2026-12-29T14:07:09Z.
fn printed(tag: &str, expressions: &[String]) -> Vec<String> {
    let fields: String = expressions
        .iter()
        .enumerate()
        .map(|(i, e)| {
            format!(
                r#"<textField><reportElement x="0" y="{}" width="555" height="12"/><textFieldExpression><![CDATA[{e}]]></textFieldExpression></textField>"#,
                i * 12
            )
        })
        .collect();
    let template = format!(
        r#"<jasperReport name="given" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" whenNoDataType="AllSectionsNoDetail">
  <parameter name="loc" class="java.util.Locale"/>
  <parameter name="posix" class="java.util.Locale"/>
  <parameter name="none" class="java.util.Locale"/>
  <title><band height="{}">{fields}</band></title>
</jasperReport>"#,
        expressions.len() * 12
    );
    let mut params = serde_json::json!({"loc": "es_ES", "posix": "es_ES_POSIX"});
    // A null REPORT_LOCALE, which JasperReports fills in, instead of none.
    if let Some(tag) = tag.strip_suffix(" null") {
        params["REPORT_LOCALE"] = serde_json::Value::Null;
        return template_lines(&template, Renderer::new().locale(tag), params);
    }
    template_lines(&template, Renderer::new().locale(tag), params)
}

fn date_with(second: &str) -> String {
    format!(r#"new java.text.SimpleDateFormat("EEEE d MMMM yyyy", {second}).format(new java.util.Date(1798553229000L))"#)
}

fn number_with(symbols: &str) -> String {
    format!(r##"new java.text.DecimalFormat("#,##0.00 ¤", {symbols}).format(1234567.5)"##)
}

/// A date format made with a locale writes in it, whatever the report's: the texts are what
/// JasperReports 6.20.6 fills on Java 21, the same in reports of en_US and es_DO.
#[test]
fn a_date_format_writes_in_the_locale_it_is_given() {
    let cases = [
        ("java.util.Locale.US", "Tuesday 29 December 2026"),
        ("Locale.FRANCE", "mardi 29 décembre 2026"),
        ("java.util.Locale.GERMAN", "Dienstag 29 Dezember 2026"),
        ("java.util.Locale.ITALY", "martedì 29 dicembre 2026"),
        ("java.util.Locale.JAPAN", "火曜日 29 12月 2026"),
        ("$P{loc}", "martes 29 diciembre 2026"),
        ("(1 > 0 ? java.util.Locale.CANADA_FRENCH : java.util.Locale.UK)", "mardi 29 décembre 2026"),
    ];
    let expressions: Vec<_> = cases.iter().map(|(locale, _)| date_with(locale)).collect();
    let expected: Vec<_> = cases.iter().map(|&(_, text)| text).collect();
    for tag in ["en_US", "es_DO", "de_DE"] {
        assert_eq!(printed(tag, &expressions), expected, "{tag}");
    }
}

/// The years follow the locale a date format is given too, whatever the report's: Buddhist for
/// th_TH alone, and Gregorian for en_US in a Thai report. (JasperReports 6.20.6 on Java 21.)
#[test]
fn a_date_format_counts_years_as_the_locale_it_is_given() {
    let cases = [
        ("java.util.Locale.US", "Tuesday 29 December 2026"),
        (r#"new java.util.Locale("th", "TH")"#, "วันอังคาร 29 ธันวาคม 2569"),
        (r#"java.util.Locale.forLanguageTag("th-TH")"#, "วันอังคาร 29 ธันวาคม 2569"),
        (r#"new java.util.Locale("th")"#, "วันอังคาร 29 ธันวาคม 2026"),
        (r#"new java.util.Locale("th", "US")"#, "วันอังคาร 29 ธันวาคม 2026"),
    ];
    let expressions: Vec<_> = cases.iter().map(|(locale, _)| date_with(locale)).collect();
    let expected: Vec<_> = cases.iter().map(|&(_, text)| text).collect();
    for tag in ["en_US", "th", "th_TH"] {
        assert_eq!(printed(tag, &expressions), expected, "{tag}");
    }
}

/// The same for a number format made with the symbols of a locale.
#[test]
fn a_number_format_writes_with_the_symbols_it_is_given() {
    let cases = [
        ("new java.text.DecimalFormatSymbols(java.util.Locale.US)", "1,234,567.50 $"),
        ("new java.text.DecimalFormatSymbols(java.util.Locale.UK)", "1,234,567.50 £"),
        ("new java.text.DecimalFormatSymbols(Locale.FRANCE)", "1\u{202F}234\u{202F}567,50 €"),
        ("new java.text.DecimalFormatSymbols(java.util.Locale.CANADA_FRENCH)", "1\u{A0}234\u{A0}567,50 $"),
        ("new java.text.DecimalFormatSymbols(java.util.Locale.GERMAN)", "1.234.567,50 ¤"),
        ("new java.text.DecimalFormatSymbols($P{loc})", "1.234.567,50 €"),
        ("java.text.DecimalFormatSymbols.getInstance(java.util.Locale.GERMANY)", "1.234.567,50 €"),
        (
            "(1 > 0 ? new java.text.DecimalFormatSymbols(java.util.Locale.FRANCE) : new java.text.DecimalFormatSymbols(java.util.Locale.US))",
            "1\u{202F}234\u{202F}567,50 €",
        ),
    ];
    let expressions: Vec<_> = cases.iter().map(|(symbols, _)| number_with(symbols)).collect();
    let expected: Vec<_> = cases.iter().map(|&(_, text)| text).collect();
    for tag in ["en_US", "es_DO", "de_DE"] {
        assert_eq!(printed(tag, &expressions), expected, "{tag}");
    }
}

/// Every way to name a locale in an expression, with the date and the number JasperReports
/// 6.20.6 writes for it on Java 21.
#[test]
fn a_locale_is_made_as_java_makes_it() {
    let cases = [
        (r#"new java.util.Locale("es", "ES")"#, "martes 29 diciembre 2026", "1.234.567,50 €"),
        (r#"new Locale("fr")"#, "mardi 29 décembre 2026", "1\u{202F}234\u{202F}567,50 ¤"),
        (r#"new java.util.Locale("ES", "do")"#, "martes 29 diciembre 2026", "1,234,567.50 RD$"),
        (r#"new java.util.Locale("de", "")"#, "Dienstag 29 Dezember 2026", "1.234.567,50 ¤"),
        (r#"new java.util.Locale("es", "Spain")"#, "martes 29 diciembre 2026", "1.234.567,50 ¤"),
        (r#"new java.util.Locale("es", "ES", "POSIX")"#, "martes 29 diciembre 2026", "1.234.567,50 €"),
        (r#"java.util.Locale.of("it", "IT")"#, "martedì 29 dicembre 2026", "1.234.567,50 €"),
        (r#"java.util.Locale.forLanguageTag("es-ES")"#, "martes 29 diciembre 2026", "1.234.567,50 €"),
        (r#"java.util.Locale.forLanguageTag("fr-Latn-CA")"#, "mardi 29 décembre 2026", "1\u{A0}234\u{A0}567,50 $"),
        (r#"java.util.Locale.forLanguageTag("de-DE-u-co-phonebk")"#, "Dienstag 29 Dezember 2026", "1.234.567,50 €"),
    ];
    let dates: Vec<_> = cases.iter().map(|(locale, ..)| date_with(locale)).collect();
    let numbers: Vec<_> =
        cases.iter().map(|(locale, ..)| number_with(&format!("new java.text.DecimalFormatSymbols({locale})"))).collect();
    assert_eq!(printed("ja_JP", &dates), cases.map(|(_, date, _)| date));
    assert_eq!(printed("ja_JP", &numbers), cases.map(|(.., number)| number));
}

/// `new Locale("pt_BR")` and `forLanguageTag("es_ES")` are not the locales they look like: they
/// write numbers as the root locale does. (JasperReports 6.20.6 on Java 21.)
#[test]
fn a_misspelled_locale_is_not_guessed() {
    for locale in [r#"new java.util.Locale("pt_BR")"#, r#"java.util.Locale.forLanguageTag("es_ES")"#, "java.util.Locale.ROOT"] {
        let number = number_with(&format!("new java.text.DecimalFormatSymbols({locale})"));
        assert_eq!(printed("de_DE", &[number]), ["1,234,567.50 ¤"], "{locale}");
    }
}

/// A null locale is a NullPointerException in Java, which makes the expression null.
#[test]
fn a_null_locale_makes_the_expression_null() {
    let expressions = [
        date_with("$P{none}"),
        number_with("new java.text.DecimalFormatSymbols($P{none})"),
        number_with("java.text.DecimalFormatSymbols.getInstance($P{none})"),
        date_with("new java.util.Locale($P{none})"),
        date_with("java.util.Locale.forLanguageTag($P{none})"),
    ];
    assert_eq!(printed("en_US", &expressions), ["null"; 5]);
}

/// A second argument that names no locale leaves the report's, which stands for Java's default
/// one, and what cannot be read as a locale does not stop the report. pt_AO keeps its own
/// currency sign.
#[test]
fn without_a_locale_a_format_writes_in_the_reports() {
    let numbers = ["new java.text.DecimalFormatSymbols()", "java.text.DecimalFormatSymbols.getInstance()"].map(number_with);
    assert_eq!(printed("de_DE", &numbers), ["1.234.567,50 €"; 2]);
    assert_eq!(printed("pt_AO", &numbers), ["1\u{A0}234\u{A0}567,50 Kz"; 2]);
    let dates =
        ["java.util.Locale.getDefault()", "com.example.Reports.locale()", "$P{posix}", "$P{REPORT_LOCALE}"].map(date_with);
    assert_eq!(printed("es_ES", &dates), ["martes 29 diciembre 2026"; 4]);
    assert_eq!(printed("es_ES null", &dates), ["martes 29 diciembre 2026"; 4]);
}
