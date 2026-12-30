//! Text field patterns that name the locale's date and time styles (`medium,hide`,
//! `short,short`, `full`...), as JasperReports reads them: the patterns of Java's
//! `DateFormat.getDateTimeInstance`, `getDateInstance` and `getTimeInstance`, in the report's time
//! zone (UTC).

use ferroreport::format::{format_value, Locale};
use ferroreport::{Format, Renderer, Value};

const TEMPLATE: &str = r#"<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="styles" pageWidth="595" pageHeight="842" columnWidth="555" leftMargin="20" rightMargin="20" topMargin="20" bottomMargin="20" whenNoDataType="AllSectionsNoDetail">
  <parameter name="style" class="java.lang.String"><defaultValueExpression><![CDATA["Long,Short"]]></defaultValueExpression></parameter>
  <title><band height="220">
    <textField pattern="medium,hide"><reportElement x="0" y="0" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
    <textField pattern="short,short"><reportElement x="0" y="20" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
    <textField pattern="full"><reportElement x="0" y="40" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
    <textField pattern="hide,LONG"><reportElement x="0" y="60" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
    <textField pattern="default"><reportElement x="0" y="80" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
    <textField pattern="full,medium"><reportElement x="0" y="100" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
    <textField><reportElement x="0" y="120" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression><patternExpression><![CDATA[$P{style}]]></patternExpression></textField>
    <textField pattern="dd/MM/yyyy zzzz"><reportElement x="0" y="140" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
    <textField pattern="short"><reportElement x="0" y="180" width="555" height="20"/><textFieldExpression><![CDATA[new java.util.Date(1772719629000L)]]></textFieldExpression></textField>
  </band></title>
</jasperReport>"#;

fn lines(tag: &str) -> Vec<String> {
    let csv = Renderer::new()
        .locale(tag)
        .render_json_as(TEMPLATE, &serde_json::json!([]), &serde_json::json!({}), Format::Csv)
        .unwrap();
    String::from_utf8(csv).unwrap().lines().map(|l| l.trim_matches('"').to_string()).collect()
}

/// What JasperReports 6.20.6 (and 7.1.1) fills on Java 21 with the same template, exported to CSV.
#[test]
fn text_fields_take_the_locales_styles() {
    let rows: &[(&str, [&str; 9])] = &[
        (
            "en_US",
            [
                "Mar 5, 2026",
                "3/5/26, 2:07\u{202F}PM",
                "Thursday, March 5, 2026, 2:07:09\u{202F}PM Coordinated Universal Time",
                "2:07:09\u{202F}PM UTC",
                "Mar 5, 2026, 2:07:09\u{202F}PM",
                "Thursday, March 5, 2026, 2:07:09\u{202F}PM",
                "March 5, 2026, 2:07\u{202F}PM",
                "05/03/2026 Coordinated Universal Time",
                "3/5/26, 2:07\u{202F}PM",
            ],
        ),
        (
            "es_DO",
            [
                "5 mar 2026",
                "5/3/26, 2:07\u{202F}p.\u{A0}m.",
                "jueves, 5 de marzo de 2026, 2:07:09\u{202F}p.\u{A0}m. hora universal coordinada",
                "2:07:09\u{202F}p.\u{A0}m. UTC",
                "5 mar 2026 2:07:09\u{202F}p.\u{A0}m.",
                "jueves, 5 de marzo de 2026 2:07:09\u{202F}p.\u{A0}m.",
                "5 de marzo de 2026, 2:07\u{202F}p.\u{A0}m.",
                "05/03/2026 hora universal coordinada",
                "5/3/26, 2:07\u{202F}p.\u{A0}m.",
            ],
        ),
        (
            "de_DE",
            [
                "05.03.2026",
                "05.03.26, 14:07",
                "Donnerstag, 5. März 2026, 14:07:09 Koordinierte Weltzeit",
                "14:07:09 UTC",
                "05.03.2026, 14:07:09",
                "Donnerstag, 5. März 2026, 14:07:09",
                "5. März 2026, 14:07",
                "05/03/2026 Koordinierte Weltzeit",
                "05.03.26, 14:07",
            ],
        ),
        (
            "fr_CA",
            [
                "5 mars 2026",
                "2026-03-05 14 h 07",
                "jeudi 5 mars 2026, 14 h 07 min 09 s temps universel coordonné",
                "14 h 07 min 09 s UTC",
                "5 mars 2026, 14 h 07 min 09 s",
                "jeudi 5 mars 2026, 14 h 07 min 09 s",
                "5 mars 2026 14 h 07",
                "05/03/2026 temps universel coordonné",
                "2026-03-05 14 h 07",
            ],
        ),
        (
            "ja_JP",
            [
                "2026/03/05",
                "2026/03/05 14:07",
                "2026年3月5日木曜日 14時07分09秒 協定世界時",
                "14:07:09 UTC",
                "2026/03/05 14:07:09",
                "2026年3月5日木曜日 14:07:09",
                "2026年3月5日 14:07",
                "05/03/2026 協定世界時",
                "2026/03/05 14:07",
            ],
        ),
        (
            "th_TH",
            [
                "5 มี.ค. 2569",
                "5/3/69 14:07",
                "วันพฤหัสบดีที่ 5 มีนาคม พุทธศักราช 2569 14 นาฬิกา 07 นาที 09 วินาที เวลาสากลเชิงพิกัด",
                "14 นาฬิกา 07 นาที 09 วินาที UTC",
                "5 มี.ค. 2569 14:07:09",
                "วันพฤหัสบดีที่ 5 มีนาคม พุทธศักราช 2569 14:07:09",
                "5 มีนาคม 2569 14:07",
                "05/03/2569 เวลาสากลเชิงพิกัด",
                "5/3/69 14:07",
            ],
        ),
        (
            "th",
            [
                "5 มี.ค. 2026",
                "5/3/26 14:07",
                "วันพฤหัสบดีที่ 5 มีนาคม ค.ศ. 2026 14 นาฬิกา 07 นาที 09 วินาที เวลาสากลเชิงพิกัด",
                "14 นาฬิกา 07 นาที 09 วินาที UTC",
                "5 มี.ค. 2026 14:07:09",
                "วันพฤหัสบดีที่ 5 มีนาคม ค.ศ. 2026 14:07:09",
                "5 มีนาคม ค.ศ. 2026 14:07",
                "05/03/2026 เวลาสากลเชิงพิกัด",
                "5/3/26 14:07",
            ],
        ),
        (
            "pt_PT",
            [
                "05/03/2026",
                "05/03/26, 14:07",
                "quinta-feira, 5 de março de 2026, 14:07:09 Hora Coordenada Universal",
                "14:07:09 UTC",
                "05/03/2026, 14:07:09",
                "quinta-feira, 5 de março de 2026, 14:07:09",
                "5 de março de 2026, 14:07",
                "05/03/2026 Hora Coordenada Universal",
                "05/03/26, 14:07",
            ],
        ),
        (
            "en_PK",
            [
                "05-Mar-2026",
                "05/03/2026, 2:07\u{202F}pm",
                "Thursday, 5 March 2026, 2:07:09\u{202F}pm Coordinated Universal Time",
                "2:07:09\u{202F}pm UTC",
                "05-Mar-2026, 2:07:09\u{202F}pm",
                "Thursday, 5 March 2026, 2:07:09\u{202F}pm",
                "5 March 2026, 2:07\u{202F}pm",
                "05/03/2026 Coordinated Universal Time",
                "05/03/2026, 2:07\u{202F}pm",
            ],
        ),
        (
            "it_CH",
            [
                "5 mar 2026",
                "05.03.26, 14:07",
                "giovedì, 5 marzo 2026 14:07:09 Tempo coordinato universale",
                "14:07:09 UTC",
                "5 mar 2026, 14:07:09",
                "giovedì, 5 marzo 2026, 14:07:09",
                "5 marzo 2026, 14:07",
                "05/03/2026 Tempo coordinato universale",
                "05.03.26, 14:07",
            ],
        ),
    ];
    for (tag, want) in rows {
        for alias in [tag.to_string(), tag.to_lowercase().replace('_', "-")] {
            assert_eq!(lines(&alias), want, "{alias}");
        }
    }
}

/// `tests/data/date_styles.txt`: what JasperReports' `DefaultFormatFactory.createDateFormat`
/// prints in UTC for 2026-03-05 14:07:09, for every locale Java 21 has in the languages
/// ferroreport has data for (and a few tags it does not have), with each date style, each time
/// style, both, and no pattern.
#[test]
fn every_locales_styles_are_javas() {
    let when = chrono::NaiveDate::from_ymd_opt(2026, 3, 5).unwrap().and_hms_opt(14, 7, 9).unwrap();
    let mut checked = 0;
    for line in include_str!("data/date_styles.txt").lines() {
        let mut parts = line.split('\t');
        let (tag, pattern, want) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        let want = if want == "(empty)" { "" } else { want };
        let pattern = (pattern != "<null>").then_some(pattern);
        assert_eq!(format_value(&Value::Date(when), pattern, Locale::from_tag(tag)), want, "{tag} {pattern:?}");
        checked += 1;
    }
    assert_eq!(checked, 222 * 16);
}

#[test]
fn style_words_are_read_as_jasperreports_reads_them() {
    let when = chrono::NaiveDate::from_ymd_opt(2026, 3, 5).unwrap().and_hms_opt(14, 7, 9).unwrap();
    let us = Locale::from_tag("en_US");
    let text = |pattern: &str| format_value(&Value::Date(when), Some(pattern), us);
    // One word is the date and the time style; any case; `default` is `medium`.
    assert_eq!(text("MEDIUM"), "Mar 5, 2026, 2:07:09\u{202F}PM");
    assert_eq!(text("Default,SHORT"), "Mar 5, 2026, 2:07\u{202F}PM");
    assert_eq!(text("hide"), "");
    assert_eq!(text("short,hide"), "3/5/26");
    // A blank pattern is no pattern: the short date and time.
    assert_eq!(text("  "), "3/5/26, 2:07\u{202F}PM");
    // Words with spaces around them, or a third part, are not styles: JasperReports takes them
    // as a SimpleDateFormat pattern and rejects its letters; ferroreport writes the date as
    // `Date.toString()`, as for any pattern it cannot read.
    for pattern in [" medium,hide", "medium, hide", "short,short,short", "medium,"] {
        assert_eq!(text(pattern), "Thu Mar 05 14:07:09 UTC 2026", "{pattern}");
    }
}
