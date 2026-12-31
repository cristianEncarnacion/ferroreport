//! `java.text.SimpleDateFormat` pattern formatting.

use super::locale::Locale;
use chrono::{Datelike, NaiveDateTime, Timelike};

/// Formats `dt` with a SimpleDateFormat pattern. Unknown letters are rejected with `None`.
///
/// `dt` is a date and time on the clock of the report's time zone ([`super::zone::current`]),
/// which `z`, `zzzz`, `Z` and `X` write. A time that zone's clock skips is written as Java
/// writes it, later by the length of the skip.
pub fn format_date(pattern: &str, dt: &NaiveDateTime, locale: &Locale) -> Option<String> {
    let zone = super::zone::current();
    let normalized = zone.normalize(*dt);
    let dt = &normalized;
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    // Java uses the standalone month names for `L`, and for `M` when the pattern has one field only.
    let lone_field = has_single_field(&chars);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            if chars.get(i + 1) == Some(&'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if !c.is_ascii_alphabetic() {
            out.push(c);
            i += 1;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        i += n;
        let pad = |v: i64, w: usize| format!("{:0w$}", v, w = w);
        match c {
            'y' | 'Y' => {
                let y = locale.year(dt.year()) as i64;
                out.push_str(&if n == 2 { pad(y.rem_euclid(100), 2) } else { pad(y, n) });
            }
            'M' | 'L' => {
                let m = dt.month0() as usize;
                let standalone = c == 'L' || lone_field;
                out.push_str(&match n {
                    1 | 2 => pad(m as i64 + 1, n),
                    3 if standalone => locale.standalone_short_months()[m].to_string(),
                    3 => locale.short_months[m].to_string(),
                    _ if standalone => locale.standalone_months()[m].to_string(),
                    _ => locale.months[m].to_string(),
                });
            }
            'd' => out.push_str(&pad(dt.day() as i64, n)),
            'D' => out.push_str(&pad(dt.ordinal() as i64, n)),
            'E' => {
                let w = dt.weekday().num_days_from_sunday() as usize;
                out.push_str(if n >= 4 { locale.weekdays[w] } else { locale.short_weekdays[w] });
            }
            'u' => out.push_str(&pad(dt.weekday().number_from_monday() as i64, n)),
            'a' => out.push_str(locale.am_pm[(dt.hour() >= 12) as usize]),
            'H' => out.push_str(&pad(dt.hour() as i64, n)),
            'k' => out.push_str(&pad(if dt.hour() == 0 { 24 } else { dt.hour() as i64 }, n)),
            'K' => out.push_str(&pad((dt.hour() % 12) as i64, n)),
            'h' => out.push_str(&pad(if dt.hour() % 12 == 0 { 12 } else { (dt.hour() % 12) as i64 }, n)),
            'm' => out.push_str(&pad(dt.minute() as i64, n)),
            's' => out.push_str(&pad(dt.second() as i64, n)),
            'S' => out.push_str(&pad((dt.nanosecond() / 1_000_000) as i64, n)),
            // The zone's name in the locale's language: for UTC, `UTC` in every locale.
            'z' => out.push_str(&zone.name(*dt, n >= 4, locale)),
            'Z' | 'X' => {
                // Java writes whole minutes, the seconds of an old local mean time cut off.
                let minutes = zone.offset_at(*dt).0 / 60;
                let (sign, hours, minutes) = (if minutes < 0 { '-' } else { '+' }, minutes.abs() / 60, minutes.abs() % 60);
                match (c, n) {
                    ('Z', _) => out.push_str(&format!("{sign}{hours:02}{minutes:02}")),
                    (_, _) if hours == 0 && minutes == 0 => out.push('Z'),
                    (_, 1) => out.push_str(&format!("{sign}{hours:02}")),
                    (_, 2) => out.push_str(&format!("{sign}{hours:02}{minutes:02}")),
                    _ => out.push_str(&format!("{sign}{hours:02}:{minutes:02}")),
                }
            }
            'G' => {
                // Java's default GregorianCalendar starts AD at Julian 0001-01-01,
                // which is proleptic Gregorian 0000-12-30 (Chrono day -1).
                out.push_str(locale.eras(n >= 4)[(dt.num_days_from_ce() >= -1) as usize]);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// The SimpleDateFormat pattern of a text field pattern that names the locale's date and time
/// styles, as JasperReports reads one (`DefaultFormatFactory.createDateFormat`): `date,time`,
/// or one style for both (`medium` is `medium,medium`), each `short`, `medium`, `long`, `full`,
/// `default` (medium) or `hide` (that part left out), in any case. The date and the time are put
/// together as `DateFormat.getDateTimeInstance` puts them. `None` when `pattern` is not one.
pub(crate) fn style_pattern(pattern: &str, locale: &Locale) -> Option<String> {
    let (date, time) = match pattern.split_once(',') {
        Some((date, time)) => (style(date)?, style(time)?),
        None => {
            let both = style(pattern)?;
            (both, both)
        }
    };
    let styles = super::styles::styles(locale.tag);
    Some(match (date, time) {
        (Some(d), Some(t)) => [styles.date[d], styles.glue[d.max(t)], styles.time[t]].concat(),
        (Some(d), None) => styles.date[d].to_string(),
        (None, Some(t)) => styles.time[t].to_string(),
        (None, None) => String::new(),
    })
}

/// A style word of [`style_pattern`]: `Some(None)` for `hide`, `Some(Some(style))` with
/// `java.text.DateFormat`'s numbering (FULL 0 to SHORT 3) for the others.
fn style(word: &str) -> Option<Option<usize>> {
    let styles = [("full", 0), ("long", 1), ("medium", 2), ("default", 2), ("short", 3)];
    if word.eq_ignore_ascii_case("hide") {
        return Some(None);
    }
    styles.iter().find(|(name, _)| word.eq_ignore_ascii_case(name)).map(|&(_, n)| Some(n))
}

/// True when the pattern has a single field (one run of one letter outside quotes), whatever
/// text surrounds it, as in `MMM`, `MMM.` or `'Mes:' MMMM`.
fn has_single_field(chars: &[char]) -> bool {
    let (mut fields, mut i) = (0, 0);
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i += 1;
        } else if c.is_ascii_alphabetic() {
            fields += 1;
            while chars.get(i) == Some(&c) {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    fields == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::locale::{EN_US, ES_DO};
    use chrono::NaiveDate;

    #[test]
    fn formats_common_patterns() {
        let dt = NaiveDate::from_ymd_opt(2026, 3, 5).unwrap().and_hms_opt(14, 7, 9).unwrap();
        assert_eq!(format_date("dd/MM/yyyy", &dt, &EN_US).unwrap(), "05/03/2026");
        assert_eq!(format_date("MMM d, yyyy h:mm a", &dt, &EN_US).unwrap(), "Mar 5, 2026 2:07 PM");
        assert_eq!(format_date("EEEE d 'de' MMMM 'de' yyyy", &dt, &ES_DO).unwrap(), "jueves 5 de marzo de 2026");
        assert_eq!(format_date("yy-MM-dd HH:mm:ss", &dt, &EN_US).unwrap(), "26-03-05 14:07:09");
        assert_eq!(format_date("'Q''s' yyyy", &dt, &EN_US).unwrap(), "Q's 2026");
        // Values printed by Java 21.0.13 for es-DO.
        assert_eq!(format_date("EEE MMM hh:mm a", &dt, &ES_DO).unwrap(), "jue mar 02:07 p.\u{A0}m.");
    }

    #[test]
    fn era_names_are_javas() {
        // DateFormatSymbols and SimpleDateFormat on Java 21.0.2 (CLDR), including regional differences.
        for (tag, [bc, ad]) in [
            ("en_US", ["BC", "AD"]),
            ("en_GB", ["BC", "AD"]),
            ("es", ["a. C.", "d. C."]),
            ("es_ES", ["a. C.", "d. C."]),
            ("es_EA", ["a. C.", "d. C."]),
            ("es_IC", ["a. C.", "d. C."]),
            ("es_GQ", ["a. C.", "d. C."]),
            ("es_PH", ["a. C.", "d. C."]),
            ("es_MX", ["a.C.", "d.C."]),
            ("es_DO", ["a.C.", "d.C."]),
            ("es_419", ["a.C.", "d.C."]),
            ("es_AR", ["a.C.", "d.C."]),
            ("es_XX", ["a. C.", "d. C."]),
            ("fr", ["av. J.-C.", "ap. J.-C."]),
            ("fr_CA", ["av. J.-C.", "ap. J.-C."]),
            ("fr_MC", ["av. J.-C.", "ap. J.-C."]),
            ("pt", ["a.C.", "d.C."]),
            ("pt_PT", ["a.C.", "d.C."]),
            ("pt_AO", ["a.C.", "d.C."]),
            ("it", ["a.C.", "d.C."]),
            ("it_CH", ["a.C.", "d.C."]),
            ("de", ["v. Chr.", "n. Chr."]),
            ("de_AT", ["v. Chr.", "n. Chr."]),
            ("de_LI", ["v. Chr.", "n. Chr."]),
            ("ja", ["紀元前", "西暦"]),
            ("ja_JP", ["紀元前", "西暦"]),
            ("ja_DE", ["紀元前", "西暦"]),
            ("th", ["ก่อน ค.ศ.", "ค.ศ."]),
            ("th_LA", ["ก่อน ค.ศ.", "ค.ศ."]),
        ] {
            for alias in [tag.to_string(), tag.to_lowercase().replace('_', "-")] {
                let locale = Locale::from_tag(&alias);
                for (year, era) in [(-44, bc), (0, bc), (1, ad), (2026, ad)] {
                    let dt = NaiveDate::from_ymd_opt(year, 7, 5).unwrap().and_hms_opt(0, 0, 0).unwrap();
                    for width in 1..=6 {
                        let pattern = "G".repeat(width);
                        assert_eq!(format_date(&pattern, &dt, locale).as_deref(), Some(era), "{alias} {year} {pattern}");
                    }
                }
            }
        }
    }

    /// Java 21's SimpleDateFormat for th_TH: the Buddhist era and years, zero-padded and cut to
    /// two digits as Gregorian ones are.
    #[test]
    fn thai_years_and_eras_are_buddhist() {
        let at = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(14, 7, 9).unwrap();
        for tag in ["th_TH", "th-th"] {
            let fmt = |pattern: &str, dt: &NaiveDateTime| format_date(pattern, dt, Locale::from_tag(tag)).unwrap();
            assert_eq!(fmt("y yy yyy yyyy yyyyy", &at(2026, 12, 29)), "2569 69 2569 2569 02569");
            assert_eq!(fmt("G|GG|GGG|GGGG|GGGGG", &at(2026, 12, 29)), "พ.ศ.|พ.ศ.|พ.ศ.|พุทธศักราช|พุทธศักราช");
            // The month and the day stay, leap days and the first and last of a year too.
            assert_eq!(fmt("d MMM yyyy", &at(2024, 2, 29)), "29 ก.พ. 2567");
            assert_eq!(fmt("d MMM yyyy", &at(2026, 1, 1)), "1 ม.ค. 2569");
            assert_eq!(fmt("d MMM yyyy", &at(2025, 12, 31)), "31 ธ.ค. 2568");
            assert_eq!(fmt("d MMM yyyy G yy", &at(1957, 5, 1)), "1 พ.ค. 2500 พ.ศ. 00");
            assert_eq!(fmt("d/M/yyyy", &at(9999, 12, 31)), "31/12/10542");
        }
        // The era starts with year 1 of the Gregorian one, as Java's calendar has it.
        for (millis, era) in [(-62135769600001, "BC BC"), (-62135769600000, "พ.ศ. พุทธศักราช")] {
            let dt = chrono::DateTime::from_timestamp_millis(millis).unwrap().naive_utc();
            assert_eq!(format_date("G GGGG", &dt, Locale::from_tag("th_TH")).unwrap(), era);
        }
    }

    #[test]
    fn era_patterns_keep_literals_and_other_fields() {
        let dt = NaiveDate::from_ymd_opt(2026, 7, 5).unwrap().and_hms_opt(14, 7, 9).unwrap();
        let locale = Locale::from_tag("ja_JP");
        assert_eq!(format_date("G yyyy-MM-dd HH:mm:ss", &dt, locale).unwrap(), "西暦 2026-07-05 14:07:09");
        assert_eq!(format_date("'G' yyyy-MM-dd", &dt, locale).unwrap(), "G 2026-07-05");
        assert_eq!(format_date("''G 'G''G'", &dt, locale).unwrap(), "'西暦 G'G");
        assert_eq!(format_date("G q", &dt, locale), None);
        assert_eq!(format_date("G", &dt, Locale::from_tag("ko_KR")).unwrap(), "AD");
        assert_eq!(format_date("G", &dt, Locale::from_tag("invalid")).unwrap(), "AD");
        // Java's default calendar era boundary; existing proleptic Gregorian date fields stay unchanged.
        for (millis, era, date) in [
            (-62135769600001, "BC", "0000-12-29"),
            (-62135769600000, "AD", "0000-12-30"),
            (-62135683200000, "AD", "0000-12-31"),
            (-62135596800000, "AD", "0001-01-01"),
        ] {
            let dt = chrono::DateTime::from_timestamp_millis(millis).unwrap().naive_utc();
            assert_eq!(format_date("G", &dt, &EN_US).unwrap(), era);
            assert_eq!(format_date("yyyy-MM-dd", &dt, &EN_US).unwrap(), date);
        }
    }

    fn at(month: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, month, 5).unwrap().and_hms_opt(0, 0, 0).unwrap()
    }

    fn fmt(pattern: &str, month: u32, tag: &str) -> String {
        format_date(pattern, &at(month), Locale::from_tag(tag)).unwrap()
    }

    // Values printed by Java 21.0.8 (SimpleDateFormat, CLDR) for 5 of each month of 2026.
    #[test]
    fn lone_month_pattern_uses_standalone_names() {
        let rows: &[(&str, &str, [&str; 12])] = &[
            ("de_AT", "MMM", ["Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"]),
            (
                "de_AT",
                "MMMM",
                [
                    "Jänner",
                    "Februar",
                    "März",
                    "April",
                    "Mai",
                    "Juni",
                    "Juli",
                    "August",
                    "September",
                    "Oktober",
                    "November",
                    "Dezember",
                ],
            ),
            ("de_DE", "MMM", ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"]),
            (
                "de_DE",
                "MMMM",
                [
                    "Januar",
                    "Februar",
                    "März",
                    "April",
                    "Mai",
                    "Juni",
                    "Juli",
                    "August",
                    "September",
                    "Oktober",
                    "November",
                    "Dezember",
                ],
            ),
            ("es_CL", "MMM", ["ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sept.", "oct.", "nov.", "dic."]),
            (
                "es_CL",
                "MMMM",
                [
                    "enero",
                    "febrero",
                    "marzo",
                    "abril",
                    "mayo",
                    "junio",
                    "julio",
                    "agosto",
                    "septiembre",
                    "octubre",
                    "noviembre",
                    "diciembre",
                ],
            ),
            ("es_PE", "MMM", ["Ene.", "Feb.", "Mar.", "Abr.", "May.", "Jun.", "Jul.", "Ago.", "Set.", "Oct.", "Nov.", "Dic."]),
            (
                "es_PE",
                "MMMM",
                [
                    "Enero",
                    "Febrero",
                    "Marzo",
                    "Abril",
                    "Mayo",
                    "Junio",
                    "Julio",
                    "Agosto",
                    "Setiembre",
                    "Octubre",
                    "Noviembre",
                    "Diciembre",
                ],
            ),
        ];
        for (tag, pattern, names) in rows {
            let letter = pattern.replace('M', "L");
            for (m, name) in names.iter().enumerate() {
                assert_eq!(fmt(pattern, m as u32 + 1, tag), *name, "{tag} {pattern} {m}");
                assert_eq!(fmt(&letter, m as u32 + 1, tag), *name, "{tag} {letter} {m}");
            }
        }
    }

    #[test]
    fn standalone_applies_to_a_single_field_with_any_text_around_it() {
        // Java: one field and nothing else of letters outside quotes.
        assert_eq!(fmt(" MMM ", 9, "de_DE"), " Sep ");
        assert_eq!(fmt("MMM.", 9, "de_DE"), "Sep.");
        assert_eq!(fmt("'Mes:' MMMM", 9, "es_PE"), "Mes: Setiembre");
        assert_eq!(fmt("''MMM", 3, "es_PE"), "'Mar.");
        assert_eq!(fmt("MMM''", 3, "de_DE"), "Mär'");
        assert_eq!(fmt("'x'MMM", 3, "de_DE"), "xMär");
        assert_eq!(fmt("MMMMM", 9, "es_PE"), "Setiembre");
        // Two fields: format names. `L` stays standalone.
        assert_eq!(fmt("MMM LLL", 9, "de_DE"), "Sept. Sep");
        assert_eq!(fmt("MMM LLL", 9, "es_PE"), "set. Set.");
        assert_eq!(fmt("d LLL", 9, "de_DE"), "5 Sep");
        assert_eq!(fmt("d LLL", 3, "es_PE"), "5 Mar.");
        assert_eq!(fmt("LLLL yyyy", 9, "es_PE"), "Setiembre 2026");
        assert_eq!(fmt("LLLL yyyy", 3, "de_DE"), "März 2026");
    }

    #[test]
    fn month_with_other_fields_uses_format_names() {
        assert_eq!(fmt("d MMM", 9, "de_DE"), "5 Sept.");
        assert_eq!(fmt("d MMM", 1, "de_AT"), "5 Jän.");
        assert_eq!(fmt("d MMM", 9, "es_CO"), "5 sept");
        assert_eq!(fmt("d MMM", 9, "es_CL"), "5 sept");
        assert_eq!(fmt("MMMM yyyy", 9, "es_PE"), "setiembre 2026");
        assert_eq!(fmt("MMM yyyy", 9, "es_UY"), "set. 2026");
        assert_eq!(fmt("MMM yyyy", 9, "de_DE"), "Sept. 2026");
    }

    #[test]
    fn numeric_months_and_unchanged_locales_stay() {
        for tag in ["de_DE", "es_PE", "es_CL"] {
            assert_eq!(fmt("M", 9, tag), "9");
            assert_eq!(fmt("MM", 9, tag), "09");
            assert_eq!(fmt("LL", 9, tag), "09");
        }
        assert_eq!(fmt("MMM", 9, "es_ES"), "sept");
        assert_eq!(fmt("MMMM", 9, "es_CL"), "septiembre");
    }
}
