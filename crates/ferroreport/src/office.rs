//! What a template asks of the Office exports (Word, PowerPoint and Excel) beyond the layout of
//! its pages: report properties ([`OfficeSettings`]) and element properties ([`CellHints`]).
//!
//! Excel reads JasperReports' own properties (`net.sf.jasperreports.export.xls.*`): formulas,
//! the autofilter, frozen rows and columns, columns as wide as their texts and number formats.
//! Word and PowerPoint read ferroreport's (`ferroreport.export.*`), as JasperReports has no
//! equivalent: a Word document that flows as text, speaker notes, native PowerPoint tables and
//! the colors and fonts of the slide master's theme.
//!
//! @author Cristian Encarnacion

use crate::expr::Expr;
use crate::model::Color;
use crate::print::CellInfo;

/// Report property: write a Word document that flows as text (paragraphs, headings with
/// Word's heading styles, lists and tables), instead of a table per page.
pub const DOCX_FLOW: &str = "ferroreport.export.docx.flow";
/// Report property: in a flowing Word document, start with a table of contents of its
/// headings (levels 1 to 3), which Word fills in when the document is opened.
pub const DOCX_TOC: &str = "ferroreport.export.docx.toc";
/// Element property: in a flowing Word document, each line of the text is an item of a list,
/// `bullet` or `number`.
pub const DOCX_LIST: &str = "ferroreport.export.docx.list";
/// Element property: the text goes to the speaker notes of its slide, not on the slide.
pub const PPTX_NOTES: &str = "ferroreport.export.pptx.notes";
/// Report property: rows of texts laid out as a table are written as native PowerPoint tables.
pub const PPTX_TABLES: &str = "ferroreport.export.pptx.tables";
/// Report properties of the slide master's theme: `<prefix>dk1` ... `<prefix>folHlink` (colors),
/// `<prefix>font.major`, `<prefix>font.minor`, `<prefix>name` and `<prefix>background`.
pub const PPTX_THEME_PREFIX: &str = "ferroreport.export.pptx.theme.";
/// Element property: the cell holds this formula (without `=`) instead of the text.
pub const XLS_FORMULA: &str = "net.sf.jasperreports.export.xls.formula";
/// Element property: the autofilter starts (`Start`), ends (`End`) or starts and ends
/// (`Both`) at the element's cell.
pub const XLS_AUTO_FILTER: &str = "net.sf.jasperreports.export.xls.auto.filter";
/// Report property: the first row that scrolls (from 1); the rows above it are frozen.
pub const XLS_FREEZE_ROW: &str = "net.sf.jasperreports.export.xls.freeze.row";
/// Report property: the first column that scrolls (`A`, `B`...); the columns before it are frozen.
pub const XLS_FREEZE_COLUMN: &str = "net.sf.jasperreports.export.xls.freeze.column";
/// Element property: rows are frozen above (`Top`) or below (`Bottom`) the element.
pub const XLS_FREEZE_ROW_EDGE: &str = "net.sf.jasperreports.export.xls.freeze.row.edge";
/// Element property: columns are frozen before (`Left`) or after (`Right`) the element.
pub const XLS_FREEZE_COLUMN_EDGE: &str = "net.sf.jasperreports.export.xls.freeze.column.edge";
/// Report or element property: the column is as wide as its texts.
pub const XLS_AUTO_FIT_COLUMN: &str = "net.sf.jasperreports.export.xls.auto.fit.column";
/// Element property: the Excel number format of the cell, instead of the one made from the
/// text field's pattern.
pub const XLS_PATTERN: &str = "net.sf.jasperreports.export.xls.pattern";
/// Report property: numbers are written as numbers (as [`crate::xlsx::XlsxOptions::detect_cell_type`]).
pub const XLS_DETECT_CELL_TYPE: &str = "net.sf.jasperreports.export.xls.detect.cell.type";

/// The element properties read into [`CellHints`].
pub(crate) const ELEMENT_PROPERTIES: &[&str] = &[
    DOCX_LIST,
    PPTX_NOTES,
    XLS_FORMULA,
    XLS_AUTO_FILTER,
    XLS_FREEZE_ROW_EDGE,
    XLS_FREEZE_COLUMN_EDGE,
    XLS_AUTO_FIT_COLUMN,
    XLS_PATTERN,
];

/// The color slots of a theme, in the order of `<a:clrScheme>`.
pub const THEME_COLORS: [&str; 12] =
    ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];

const DEFAULT_THEME_COLORS: [Color; 12] = [
    rgb(0x000000),
    rgb(0xFFFFFF),
    rgb(0x333333),
    rgb(0xEEEEEE),
    rgb(0x2B4C7E),
    rgb(0xC0392B),
    rgb(0x1E8449),
    rgb(0x7D3C98),
    rgb(0x2E86C1),
    rgb(0xD68910),
    rgb(0x0000FF),
    rgb(0x800080),
];

/// The fonts of the default theme: the families ferroreport bundles.
pub const DEFAULT_THEME_FONT: &str = "DejaVu Sans";
/// The name of the default theme.
pub const DEFAULT_THEME_NAME: &str = "ferroreport";

const fn rgb(n: u32) -> Color {
    Color { r: (n >> 16) as u8, g: (n >> 8) as u8, b: n as u8 }
}

/// The theme of a presentation's slide master: its colors and its fonts.
#[derive(Debug, Clone, PartialEq)]
pub struct PptxTheme {
    pub name: String,
    /// In the order of [`THEME_COLORS`].
    pub colors: [Color; 12],
    /// Headings (`+mj-lt`).
    pub major_font: String,
    /// Body text (`+mn-lt`).
    pub minor_font: String,
    /// The background of the master's slides.
    pub background: Color,
}

impl Default for PptxTheme {
    fn default() -> Self {
        PptxTheme {
            name: DEFAULT_THEME_NAME.to_string(),
            colors: DEFAULT_THEME_COLORS,
            major_font: DEFAULT_THEME_FONT.to_string(),
            minor_font: DEFAULT_THEME_FONT.to_string(),
            background: Color::WHITE,
        }
    }
}

/// What a template asks of the Office exports, from its report properties.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OfficeSettings {
    /// [`DOCX_FLOW`].
    pub docx_flow: bool,
    /// [`DOCX_TOC`].
    pub docx_toc: bool,
    /// [`PPTX_TABLES`].
    pub pptx_tables: bool,
    /// [`PPTX_THEME_PREFIX`].
    pub pptx_theme: PptxTheme,
    /// [`XLS_FREEZE_ROW`]: the first row that scrolls, from 1.
    pub xls_freeze_row: Option<u32>,
    /// [`XLS_FREEZE_COLUMN`]: the first column that scrolls, from 0.
    pub xls_freeze_column: Option<u32>,
    /// [`XLS_DETECT_CELL_TYPE`].
    pub xls_detect_cell_type: bool,
    /// [`XLS_AUTO_FIT_COLUMN`] for every column.
    pub xls_auto_fit_column: bool,
    /// The currency symbol of the report's locale, for the `¤` of number patterns in Excel
    /// (set by the renderer).
    pub currency_symbol: Option<String>,
    /// The height of the report's pages (points) when it was filled as one page without
    /// pagination: a flowing Word document is paginated by Word on pages of this height.
    pub paper_height: Option<f32>,
}

fn is_true(v: &str) -> bool {
    v.trim().eq_ignore_ascii_case("true")
}

/// A color as `#RRGGBB` or `RRGGBB`.
fn hex_color(v: &str) -> Option<Color> {
    let v = v.trim();
    let digits = v.strip_prefix('#').unwrap_or(v);
    if digits.len() != 6 {
        return crate::jrxml::property_color(v);
    }
    u32::from_str_radix(digits, 16).ok().map(rgb)
}

/// A column given by its letters (`A` is 0), as Excel names them.
pub(crate) fn column_index(letters: &str) -> Option<u32> {
    let letters = letters.trim();
    if letters.is_empty() || !letters.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut n: u32 = 0;
    for c in letters.chars() {
        n = n.checked_mul(26)?.checked_add(c.to_ascii_uppercase() as u32 - 'A' as u32 + 1)?;
    }
    Some(n - 1)
}

impl OfficeSettings {
    /// The settings in a report's properties (name, value), with a warning for each value
    /// that cannot be read.
    pub(crate) fn from_properties(properties: &[(String, String)], warnings: &mut Vec<String>) -> OfficeSettings {
        let mut s = OfficeSettings::default();
        for (name, value) in properties {
            let name = name.as_str();
            match name {
                DOCX_FLOW => s.docx_flow = is_true(value),
                DOCX_TOC => s.docx_toc = is_true(value),
                PPTX_TABLES => s.pptx_tables = is_true(value),
                XLS_DETECT_CELL_TYPE => s.xls_detect_cell_type = is_true(value),
                XLS_AUTO_FIT_COLUMN => s.xls_auto_fit_column = is_true(value),
                XLS_FREEZE_ROW => match value.trim().parse::<u32>() {
                    Ok(n) if n > 1 => s.xls_freeze_row = Some(n),
                    Ok(_) => {}
                    Err(_) => warnings.push(format!("{name}=\"{value}\" is not a row number: no row is frozen")),
                },
                XLS_FREEZE_COLUMN => match column_index(value) {
                    Some(n) if n > 0 => s.xls_freeze_column = Some(n),
                    Some(_) => {}
                    None => warnings.push(format!("{name}=\"{value}\" is not a column (A, B...): no column is frozen")),
                },
                _ => {
                    let Some(key) = name.strip_prefix(PPTX_THEME_PREFIX) else { continue };
                    let theme = &mut s.pptx_theme;
                    match key {
                        "name" if !value.trim().is_empty() => theme.name = value.trim().to_string(),
                        "font.major" if !value.trim().is_empty() => theme.major_font = value.trim().to_string(),
                        "font.minor" if !value.trim().is_empty() => theme.minor_font = value.trim().to_string(),
                        "background" => match hex_color(value) {
                            Some(c) => theme.background = c,
                            None => warnings.push(format!("{name}=\"{value}\" is not a color (#RRGGBB)")),
                        },
                        _ => match THEME_COLORS.iter().position(|c| c.eq_ignore_ascii_case(key)) {
                            Some(i) => match hex_color(value) {
                                Some(c) => theme.colors[i] = c,
                                None => warnings.push(format!("{name}=\"{value}\" is not a color (#RRGGBB)")),
                            },
                            None => warnings.push(format!("{name} is not a theme setting of ferroreport")),
                        },
                    }
                }
            }
        }
        s
    }
}

/// Where an autofilter starts or ends ([`XLS_AUTO_FILTER`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterEdge {
    Start,
    End,
    Both,
}

/// Which side of an element rows are frozen on ([`XLS_FREEZE_ROW_EDGE`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowEdge {
    Top,
    Bottom,
}

/// Which side of an element columns are frozen on ([`XLS_FREEZE_COLUMN_EDGE`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnEdge {
    Left,
    Right,
}

/// The kind of list a text is in a flowing Word document ([`DOCX_LIST`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Number,
}

/// What a printed text asks of the Office exports, from its element's properties.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellHints {
    /// [`PPTX_NOTES`].
    pub notes: bool,
    /// [`DOCX_LIST`].
    pub list: Option<ListKind>,
    /// [`XLS_FORMULA`], without its `=`.
    pub formula: Option<String>,
    /// [`XLS_AUTO_FILTER`].
    pub auto_filter: Option<FilterEdge>,
    /// [`XLS_FREEZE_ROW_EDGE`].
    pub freeze_row: Option<RowEdge>,
    /// [`XLS_FREEZE_COLUMN_EDGE`].
    pub freeze_column: Option<ColumnEdge>,
    /// [`XLS_AUTO_FIT_COLUMN`] (`None`: as the report says).
    pub auto_fit: Option<bool>,
    /// [`XLS_PATTERN`].
    pub xls_pattern: Option<String>,
}

impl CellHints {
    /// Sets the hint a property names; false when the property is not one of them or its value
    /// cannot be read.
    pub(crate) fn set(&mut self, name: &str, value: &str) -> bool {
        let v = value.trim();
        match name {
            PPTX_NOTES => self.notes = is_true(v),
            DOCX_LIST => {
                self.list = match v.to_ascii_lowercase().as_str() {
                    "bullet" | "bullets" => Some(ListKind::Bullet),
                    "number" | "numbered" | "decimal" => Some(ListKind::Number),
                    _ => return false,
                }
            }
            XLS_FORMULA => self.formula = formula(v),
            XLS_AUTO_FILTER => {
                self.auto_filter = match v.to_ascii_lowercase().as_str() {
                    "start" => Some(FilterEdge::Start),
                    "end" => Some(FilterEdge::End),
                    "both" => Some(FilterEdge::Both),
                    _ => return false,
                }
            }
            XLS_FREEZE_ROW_EDGE => {
                self.freeze_row = match v.to_ascii_lowercase().as_str() {
                    "top" => Some(RowEdge::Top),
                    "bottom" => Some(RowEdge::Bottom),
                    _ => return false,
                }
            }
            XLS_FREEZE_COLUMN_EDGE => {
                self.freeze_column = match v.to_ascii_lowercase().as_str() {
                    "left" => Some(ColumnEdge::Left),
                    "right" => Some(ColumnEdge::Right),
                    _ => return false,
                }
            }
            XLS_AUTO_FIT_COLUMN => self.auto_fit = Some(is_true(v)),
            XLS_PATTERN => self.xls_pattern = Some(v.to_string()).filter(|p| !p.is_empty()),
            _ => return false,
        }
        true
    }
}

/// A formula without its leading `=`, or `None` when empty.
pub(crate) fn formula(v: &str) -> Option<String> {
    let v = v.trim();
    let v = v.strip_prefix('=').unwrap_or(v).trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// The Office hints of an element as parsed: those of fixed properties, and the expression of
/// a formula given with `<propertyExpression>`, evaluated when the element is printed.
#[derive(Debug, Clone, Default)]
pub struct ElementHints {
    pub fixed: CellHints,
    pub formula: Option<Expr>,
}

/// A Java number pattern as an Excel number format: quoted text in Java (`'USD'`) is quoted
/// in Excel (`"USD"`), the currency sign is the report's currency symbol (`"RD$"`), and the
/// other characters keep their meaning, which the two share (digits, grouping, decimals,
/// percent, per mille, exponent and the negative subpattern).
pub(crate) fn excel_number_format(pattern: &str, currency: Option<&str>) -> String {
    const CURRENCY_SIGN: char = '\u{A4}';
    const DEFAULT_CURRENCY: &str = "$";
    let mut out = String::with_capacity(pattern.len() + 8);
    let quote = |out: &mut String, s: &str| {
        if !s.is_empty() {
            out.push('"');
            out.push_str(&s.replace('"', "\\\""));
            out.push('"');
        }
    };
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    quote(&mut out, "'");
                    continue;
                }
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    if c == '\'' {
                        if chars.peek() == Some(&'\'') {
                            chars.next();
                            text.push('\'');
                            continue;
                        }
                        break;
                    }
                    text.push(c);
                }
                quote(&mut out, &text);
            }
            CURRENCY_SIGN => {
                // `¤¤` is the ISO code in Java; Excel has none, so it is the symbol too.
                while chars.peek() == Some(&CURRENCY_SIGN) {
                    chars.next();
                }
                quote(&mut out, currency.unwrap_or(DEFAULT_CURRENCY));
            }
            '#' | '0' | ',' | '.' | '%' | ';' | 'E' | '-' | ' ' | '(' | ')' | '+' | '$' | '/' | ':' => out.push(c),
            '\u{2030}' => out.push_str("\"\u{2030}\""),
            c => quote(&mut out, &c.to_string()),
        }
    }
    out
}

/// A text of a page and its box, for the layouts below.
pub(crate) type Placed<'a> = &'a CellInfo;

/// Texts whose boxes overlap vertically: a line of a page, left to right.
#[derive(Debug)]
pub(crate) struct TextLine<'a> {
    pub top: f32,
    pub bottom: f32,
    pub cells: Vec<Placed<'a>>,
}

/// A run of lines laid out as a table: as many texts on each line, starting where the texts of
/// the first line start.
#[derive(Debug)]
pub(crate) struct TableRun<'a> {
    /// Where each column starts and how wide it is (points).
    pub columns: Vec<(f32, f32)>,
    pub rows: Vec<TextLine<'a>>,
    /// How many rows at the top are headings (repeated on each page in Word).
    pub header_rows: usize,
}

/// A piece of a page in reading order: a line of texts, or lines that make a table.
#[derive(Debug)]
pub(crate) enum Block<'a> {
    Line(TextLine<'a>),
    Table(TableRun<'a>),
}

/// How far apart two starts may be and still be the same column (points).
const COLUMN_TOLERANCE: f32 = 3.0;
/// The most a gap between two rows of a table may be, in heights of the row above it.
const ROW_GAP_LIMIT: f32 = 1.5;

/// The texts of a page as lines, top to bottom (texts with the same top are on one line, as
/// is a text starting above the middle of the line before it).
pub(crate) fn lines<'a>(mut texts: Vec<Placed<'a>>) -> Vec<TextLine<'a>> {
    texts.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut out: Vec<TextLine<'a>> = Vec::new();
    for t in texts {
        match out.last_mut() {
            Some(line) if t.y < (line.top + line.bottom) / 2.0 => {
                line.bottom = line.bottom.max(t.y + t.h);
                line.cells.push(t);
            }
            _ => out.push(TextLine { top: t.y, bottom: t.y + t.h, cells: vec![t] }),
        }
    }
    for line in &mut out {
        line.cells.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    out
}

fn is_header_cell(t: &CellInfo) -> bool {
    matches!(t.tag, Some(crate::model::Tag::HeaderCell))
}

/// Whether a line has the columns of a table.
fn fits(columns: &[(f32, f32)], line: &TextLine<'_>) -> bool {
    line.cells.len() == columns.len() && line.cells.iter().zip(columns).all(|(c, (x, _))| (c.x - x).abs() <= COLUMN_TOLERANCE)
}

/// The lines of a page as blocks: runs of at least two lines with the same two or more
/// columns are tables, the other lines stay lines.
pub(crate) fn blocks<'a>(lines: Vec<TextLine<'a>>) -> Vec<Block<'a>> {
    let mut out: Vec<Block<'a>> = Vec::new();
    let mut pending: Option<TableRun<'a>> = None;
    let close = |pending: &mut Option<TableRun<'a>>, out: &mut Vec<Block<'a>>| {
        if let Some(mut run) = pending.take() {
            if run.rows.len() >= 2 {
                run.header_rows = header_rows(&run.rows);
                out.push(Block::Table(run));
            } else {
                out.extend(run.rows.into_iter().map(Block::Line));
            }
        }
    };
    for line in lines {
        if let Some(run) = pending.as_mut() {
            let last = run.rows.last().expect("a run has rows");
            let gap = line.top - last.bottom;
            if fits(&run.columns, &line) && gap <= (last.bottom - last.top) * ROW_GAP_LIMIT {
                run.rows.push(line);
                continue;
            }
            close(&mut pending, &mut out);
        }
        if line.cells.len() >= 2 {
            let columns = line.cells.iter().map(|c| (c.x, c.w)).collect();
            pending = Some(TableRun { columns, rows: vec![line], header_rows: 0 });
        } else {
            out.push(Block::Line(line));
        }
    }
    close(&mut pending, &mut out);
    out
}

/// The heading rows of a table: those whose texts are all column headings, or a first row all
/// in bold over rows that are not.
fn header_rows(rows: &[TextLine<'_>]) -> usize {
    let tagged = rows.iter().take_while(|r| r.cells.iter().all(|c| is_header_cell(c))).count();
    if tagged > 0 {
        return tagged;
    }
    let bold = |r: &TextLine<'_>| r.cells.iter().all(|c| c.font.bold);
    match rows {
        [first, second, ..] if bold(first) && !bold(second) => 1,
        _ => 0,
    }
}

/// The table's columns with their widths up to the next column (the last keeps its own).
pub(crate) fn column_widths(columns: &[(f32, f32)]) -> Vec<f32> {
    columns
        .iter()
        .enumerate()
        .map(|(i, (x, w))| match columns.get(i + 1) {
            Some((next, _)) => (next - x).max(*w).max(1.0),
            None => w.max(1.0),
        })
        .collect()
}

/// The text of each line of a text with its styled pieces: (text, style) per piece.
pub(crate) fn styled_lines(t: &CellInfo) -> Vec<Vec<(&str, crate::rich::RunStyle)>> {
    let plain = crate::rich::RunStyle { font: t.font.clone(), color: t.color, back: None, script: crate::rich::Script::Normal };
    let pieces: Vec<(&str, crate::rich::RunStyle)> = if t.runs.is_empty() {
        vec![(t.text.as_str(), plain)]
    } else {
        t.runs.iter().filter_map(|run| Some((t.text.get(run.start..run.end)?, run.style.clone()))).collect()
    };
    let mut out = vec![Vec::new()];
    for (piece, style) in pieces {
        for (i, line) in piece.split('\n').enumerate() {
            if i > 0 {
                out.push(Vec::new());
            }
            let line = line.trim_end_matches('\r');
            if !line.is_empty() {
                out.last_mut().expect("a line").push((line, style.clone()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_patterns_become_excel_formats() {
        assert_eq!(excel_number_format("#,##0.00", None), "#,##0.00");
        assert_eq!(excel_number_format("\u{A4}#,##0.00", Some("RD$")), "\"RD$\"#,##0.00");
        assert_eq!(excel_number_format("'RD$' #,##0.00;'RD$' -#,##0.00", None), "\"RD$\" #,##0.00;\"RD$\" -#,##0.00");
        assert_eq!(excel_number_format("#,##0 'días'", None), "#,##0 \"días\"");
        assert_eq!(excel_number_format("0.0%", None), "0.0%");
        assert_eq!(excel_number_format("#,##0.00 \u{A4}\u{A4}", Some("€")), "#,##0.00 \"€\"");
    }

    #[test]
    fn columns_are_named_by_letters() {
        assert_eq!(column_index("A"), Some(0));
        assert_eq!(column_index("c"), Some(2));
        assert_eq!(column_index("AA"), Some(26));
        assert_eq!(column_index("1"), None);
        assert_eq!(column_index(""), None);
    }

    #[test]
    fn settings_come_from_report_properties() {
        let props = |list: &[(&str, &str)]| list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let mut warnings = Vec::new();
        let s = OfficeSettings::from_properties(
            &props(&[
                (DOCX_FLOW, "true"),
                (PPTX_TABLES, "TRUE"),
                ("ferroreport.export.pptx.theme.accent1", "#112233"),
                ("ferroreport.export.pptx.theme.font.major", "Georgia"),
                ("ferroreport.export.pptx.theme.background", "F0F0F0"),
                (XLS_FREEZE_ROW, "2"),
                (XLS_FREEZE_COLUMN, "B"),
                ("ferroreport.export.pptx.theme.accent9", "#000000"),
                (XLS_FREEZE_ROW, "dos"),
            ]),
            &mut warnings,
        );
        assert!(s.docx_flow && s.pptx_tables && !s.docx_toc);
        assert_eq!(s.pptx_theme.colors[4], Color { r: 0x11, g: 0x22, b: 0x33 });
        assert_eq!(s.pptx_theme.major_font, "Georgia");
        assert_eq!(s.pptx_theme.minor_font, DEFAULT_THEME_FONT);
        assert_eq!(s.pptx_theme.background, Color { r: 0xF0, g: 0xF0, b: 0xF0 });
        assert_eq!(s.xls_freeze_row, Some(2));
        assert_eq!(s.xls_freeze_column, Some(1));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
    }

    #[test]
    fn hints_come_from_element_properties() {
        let mut h = CellHints::default();
        assert!(h.set(XLS_FORMULA, "=SUM(A1:A3)"));
        assert!(h.set(XLS_AUTO_FILTER, "Start"));
        assert!(h.set(XLS_FREEZE_ROW_EDGE, "Bottom"));
        assert!(h.set(DOCX_LIST, "number"));
        assert!(h.set(PPTX_NOTES, "true"));
        assert!(!h.set(XLS_AUTO_FILTER, "Middle"));
        assert!(!h.set("net.sf.jasperreports.export.xls.other", "x"));
        assert_eq!(h.formula.as_deref(), Some("SUM(A1:A3)"));
        assert_eq!(h.auto_filter, Some(FilterEdge::Start));
        assert_eq!(h.freeze_row, Some(RowEdge::Bottom));
        assert_eq!(h.list, Some(ListKind::Number));
        assert!(h.notes);
    }
}
