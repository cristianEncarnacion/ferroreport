//! The filler: walks the data source, computes variables and groups, paginates bands and
//! produces a [`PrintDocument`].
//!
//! Evaluation follows JasperReports' three modes:
//! * group footers see the previous record and the variables before the current record;
//! * page footers printed by a page break see variables without the record being moved to
//!   the next page;
//! * detail bands see variables that include the current record.

use crate::data::Record;
use crate::error::{Error, Result};
use crate::expr::{truthy, EvalEnv, Expr, Scope};
use crate::fonts::FontSet;
use crate::format::format_value;
use crate::image::{ImageData, ImageStore};
use crate::model::*;
use crate::print::*;
use crate::text::{break_lines_hyphenated, text_after_lines, text_before_line, vertical_metrics, Measure};
use crate::value::{JavaType, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[path = "book.rs"]
mod book;
pub(crate) use book::is_book;
#[path = "groups.rs"]
pub(crate) mod groups;
#[path = "ordered.rs"]
pub(crate) mod ordered;

// ---------------------------------------------------------------------------------------------
// Variables

#[derive(Debug, Clone)]
struct VarDef {
    name: String,
    class: JavaType,
    calculation: Calculation,
    reset: ResetType,
    /// When the variable takes a new value in: with every row (`None`), or once for each
    /// group, page or column (`incrementType`).
    increment: ResetType,
    expression: Option<Expr>,
    initial: Option<Expr>,
}

#[derive(Debug, Clone, Default)]
struct VarState {
    value: Value,
    initialized: bool,
    count: i64,
    sum: Option<Value>,
    distinct: HashSet<String>,
    mean: f64,
    m2: f64,
}

fn add_values(a: &Value, b: &Value, class: JavaType) -> Value {
    match class {
        JavaType::Integer | JavaType::Short | JavaType::Byte => {
            class.coerce(Value::Int(a.java_int().unwrap_or(0).wrapping_add(b.java_int().unwrap_or(0))))
        }
        JavaType::Long => Value::Long(a.as_i64().unwrap_or(0).wrapping_add(b.as_i64().unwrap_or(0))),
        // A BigInteger does not wrap.
        JavaType::BigInteger => {
            let sum = a.big_int().unwrap_or(0) + b.big_int().unwrap_or(0);
            Value::from_big_int(sum).unwrap_or(Value::Decimal(if sum < 0 {
                rust_decimal::Decimal::MIN
            } else {
                rust_decimal::Decimal::MAX
            }))
        }
        JavaType::Float => Value::Float(a.as_f64().unwrap_or(0.0) as f32 + b.as_f64().unwrap_or(0.0) as f32),
        JavaType::BigDecimal => {
            Value::Decimal(a.as_decimal().unwrap_or_default().saturating_add(b.as_decimal().unwrap_or_default()))
        }
        _ => Value::Double(a.as_f64().unwrap_or(0.0) + b.as_f64().unwrap_or(0.0)),
    }
}

/// The average of `count` values that add up to `sum`, in the variable's class: whole numbers
/// divide as such (`JRLongAverageIncrementer`), so the digits of a large sum are not lost.
fn average(sum: &Value, count: i64, class: JavaType) -> Value {
    match class {
        JavaType::BigDecimal => {
            crate::value::jasper_divide(sum.as_decimal().unwrap_or_default(), rust_decimal::Decimal::from(count))
                .map(Value::Decimal)
                .unwrap_or(Value::Null)
        }
        JavaType::Integer | JavaType::Short | JavaType::Byte | JavaType::Long | JavaType::BigInteger if count != 0 => {
            let whole = sum.big_int().unwrap_or(0) / i128::from(count);
            class.coerce(Value::from_big_int(whole).unwrap_or_default())
        }
        _ => class.coerce(Value::Double(sum.as_f64().unwrap_or(0.0) / count as f64)),
    }
}

fn update_var(st: &mut VarState, def: &VarDef, ev: Value) {
    let first = !st.initialized;
    st.initialized = true;
    let class = def.class;
    match def.calculation {
        Calculation::Nothing => st.value = class.coerce(ev),
        // Set from outside (subreport return values); the variable keeps its value.
        Calculation::System => {}
        Calculation::First => {
            if first {
                st.value = class.coerce(ev);
            }
        }
        Calculation::Count => {
            if first {
                st.count = 0;
            }
            if !ev.is_null() {
                st.count += 1;
            }
            st.value = class.coerce(Value::Long(st.count));
            if matches!(class, JavaType::Object | JavaType::Number) {
                st.value = Value::Int(st.count as i32);
            }
        }
        Calculation::DistinctCount => {
            if !ev.is_null() {
                st.distinct.insert(ev.to_java_string());
            }
            st.value = class.coerce(Value::Long(st.distinct.len() as i64));
        }
        Calculation::Sum => {
            if !ev.is_null() {
                st.sum = Some(match (&st.sum, first) {
                    (Some(s), false) => add_values(s, &ev, class),
                    _ => class.coerce(ev),
                });
            } else if first {
                st.sum = None;
            }
            if let Some(s) = &st.sum {
                st.value = s.clone();
            } else if first {
                st.value = Value::Null;
            }
        }
        Calculation::Average => {
            if first {
                st.count = 0;
                st.sum = None;
            }
            if !ev.is_null() {
                st.count += 1;
                st.sum = Some(match &st.sum {
                    Some(s) => add_values(s, &ev, class),
                    None => class.coerce(ev),
                });
            }
            if let Some(s) = &st.sum {
                st.value = average(s, st.count, class);
            }
        }
        Calculation::Highest | Calculation::Lowest => {
            if !ev.is_null() {
                let want =
                    if def.calculation == Calculation::Highest { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less };
                if st.value.is_null() || first || ev.compare(&st.value) == Some(want) {
                    st.value = class.coerce(ev);
                }
            }
        }
        Calculation::Variance | Calculation::StandardDeviation => {
            if first {
                st.count = 0;
                st.mean = 0.0;
                st.m2 = 0.0;
            }
            if let Some(x) = ev.as_f64() {
                st.count += 1;
                let delta = x - st.mean;
                st.mean += delta / st.count as f64;
                st.m2 += delta * (x - st.mean);
            }
            if st.count > 0 {
                // Jasper uses the population variance (divides by n).
                let var = st.m2 / st.count as f64;
                let v = if def.calculation == Calculation::Variance { var } else { var.sqrt() };
                st.value = class.coerce(Value::Double(v));
            }
        }
    }
}

/// An expression's value, as JasperReports evaluates it: what Java would throw as a
/// `NullPointerException` (a method called on null, null in arithmetic) makes the whole
/// expression null instead of failing the report (`net.sf.jasperreports.evaluator.ignore.npe`,
/// true by default).
fn eval(expr: &Expr, scope: &dyn Scope, env: &EvalEnv) -> Result<Value> {
    match crate::expr::eval(expr, scope, env) {
        Err(e) if crate::expr::eval::is_null_pointer(&e) => Ok(Value::Null),
        other => other,
    }
}

/// The value of a print-when expression, a conditional style's condition or an
/// increment-when expression: null is false, as in JasperReports.
fn condition(v: &Value, env: &EvalEnv) -> Result<bool> {
    if v.is_null() {
        Ok(false)
    } else {
        truthy(v, env)
    }
}

// ---------------------------------------------------------------------------------------------
// Scope

struct Ctx<'a> {
    record: Option<&'a Record>,
    report: &'a Report,
    params: &'a HashMap<String, Value>,
    vars: &'a [VarState],
    var_index: &'a HashMap<String, usize>,
    page_number: i32,
    column_number: i32,
    /// `MASTER_CURRENT_PAGE` and `MASTER_TOTAL_PAGES`: set only while an element with
    /// `evaluationTime="Master"` is resolved, null everywhere else (as in JasperReports).
    master: Option<(i32, i32)>,
}

impl Scope for Ctx<'_> {
    fn field(&self, name: &str) -> Result<Value> {
        if self.report.field(name).is_none() {
            return Err(Error::eval(format!("field `{name}` is not declared")));
        }
        Ok(self.record.and_then(|r| r.get(name).cloned()).unwrap_or(Value::Null))
    }
    fn param(&self, name: &str) -> Result<Value> {
        // The JSON data source: its current row, for `subDataSource("path")`.
        if name == "REPORT_DATA_SOURCE" {
            if let Some(row) = self.record.and_then(|r| r.get(crate::data::ROW_KEY)) {
                return Ok(row.clone());
            }
        }
        self.params.get(name).cloned().ok_or_else(|| Error::eval(format!("parameter `{name}` is not declared")))
    }
    fn variable(&self, name: &str) -> Result<Value> {
        match name {
            "PAGE_NUMBER" => Ok(Value::Int(self.page_number)),
            "COLUMN_NUMBER" => Ok(Value::Int(self.column_number)),
            "MASTER_CURRENT_PAGE" => Ok(self.master.map_or(Value::Null, |m| Value::Int(m.0))),
            "MASTER_TOTAL_PAGES" => Ok(self.master.map_or(Value::Null, |m| Value::Int(m.1))),
            _ => self
                .var_index
                .get(name)
                .map(|&i| self.vars[i].value.clone())
                .ok_or_else(|| Error::eval(format!("variable `{name}` is not declared"))),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Rows, limits and where pages go

/// A row of the data source: borrowed, or owned when it arrives from a stream.
pub type Row<'a> = std::borrow::Cow<'a, Record>;

/// Rows arriving one at a time.
pub type RowIter<'a> = Box<dyn Iterator<Item = Result<Record>> + 'a>;

enum RowSource<'a> {
    Slice(std::slice::Iter<'a, Record>),
    Stream(RowIter<'a>),
    /// Rows read already, and counted, in the order of the sort fields (see [`ordered`]).
    Sorted(std::vec::IntoIter<Row<'a>>),
}

/// The rows of the report being filled. Only the current row and the one before it are
/// kept, unless the report needs them all (a crosstab over the report's own rows).
struct Rows<'a> {
    source: RowSource<'a>,
    seen: Vec<Row<'a>>,
    keep_all: bool,
    count: usize,
}

impl<'a> Rows<'a> {
    fn new(source: RowIter<'a>, report: &Report) -> Rows<'a> {
        Rows { source: RowSource::Stream(source), seen: Vec::new(), keep_all: needs_all_rows(report), count: 0 }
    }

    fn from_slice(records: &'a [Record], report: &Report) -> Rows<'a> {
        Rows { source: RowSource::Slice(records.iter()), seen: Vec::new(), keep_all: needs_all_rows(report), count: 0 }
    }

    /// Moves to the next row; false at the end (the last row stays current). Every row read
    /// counts toward the render's row limit, kept with `images`.
    fn advance(&mut self, images: &mut ImageStore) -> Result<bool> {
        let next = match &mut self.source {
            RowSource::Slice(it) => it.next().map(|r| Ok(Row::Borrowed(r))),
            RowSource::Stream(it) => it.next().map(|r| r.map(Row::Owned)),
            RowSource::Sorted(it) => it.next().map(Ok),
        };
        match next {
            Some(row) => {
                let row = row?;
                if !matches!(self.source, RowSource::Sorted(_)) {
                    count_rows(images, 1)?;
                }
                if !self.keep_all && self.seen.len() >= 2 {
                    self.seen.remove(0);
                }
                self.seen.push(row);
                self.count += 1;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Leaves the current row out: the one before it is current again.
    fn take_back(&mut self) {
        self.seen.pop();
        self.count -= 1;
    }

    fn current(&self) -> Option<&Record> {
        self.seen.last().map(|r| r.as_ref())
    }

    fn record(&self, mode: Values) -> Option<&Record> {
        match mode {
            Values::Old if self.seen.len() >= 2 => Some(self.seen[self.seen.len() - 2].as_ref()),
            _ => self.current(),
        }
    }

    fn seen(&self) -> &[Row<'a>] {
        &self.seen
    }
}

/// Whether filling `report` reads rows again after printing them.
fn needs_all_rows(report: &Report) -> bool {
    fn any(elements: &[Element]) -> bool {
        elements.iter().any(|e| match &e.kind {
            ElementKind::Crosstab(ct) => ct.run.is_none(),
            ElementKind::Frame { children, .. } => any(children),
            _ => false,
        })
    }
    let r = report;
    [
        &r.background,
        &r.title,
        &r.page_header,
        &r.column_header,
        &r.column_footer,
        &r.page_footer,
        &r.last_page_footer,
        &r.summary,
        &r.no_data,
    ]
    .into_iter()
    .flatten()
    .chain(r.detail.iter())
    .chain(r.groups.iter().flat_map(|g| g.header.iter().chain(g.footer.iter())))
    .any(|b| any(&b.elements))
}

/// What one render may use. Rendering stops with [`Error::Limit`] when it goes over.
#[derive(Debug, Clone, Copy, Default)]
pub struct Limits {
    /// Most pages a report may have.
    pub max_pages: Option<usize>,
    /// Longest a render may take (checked while filling).
    pub timeout: Option<std::time::Duration>,
}

impl Limits {
    fn check_pages(&self, pages: usize) -> Result<()> {
        match self.max_pages {
            Some(max) if pages > max => Err(Error::Limit(format!("the report has more than {max} pages"))),
            _ => Ok(()),
        }
    }

    /// When a render started now must be done, with the time it was given.
    fn deadline(&self) -> Option<(std::time::Instant, std::time::Duration)> {
        self.timeout.map(|t| (std::time::Instant::now() + t, t))
    }
}

/// Stops a render that has run past its deadline. The deadline travels with the image
/// store, which every nested fill (subreports, tables, lists) shares.
fn check_time(images: &ImageStore) -> Result<()> {
    match images.deadline {
        Some((deadline, given)) if std::time::Instant::now() > deadline => {
            Err(Error::Limit(format!("rendering took longer than {} s", given.as_secs_f32())))
        }
        _ => Ok(()),
    }
}

/// Counts `n` rows read toward the render's row limit ([`crate::Renderer::max_rows`]): the
/// report's own rows and those of its subreports, tables, lists, charts and crosstabs. The
/// count travels with the image store, as the deadline does.
fn count_rows(images: &mut ImageStore, n: usize) -> Result<()> {
    images.rows_read = images.rows_read.saturating_add(n);
    match images.max_rows {
        Some(max) if images.rows_read > max => Err(Error::Limit(format!("the report reads more than {max} rows"))),
        _ => Ok(()),
    }
}

/// How many rows a query needs to give to reach the row limit and go one past it: reading
/// more would only be thrown away.
fn rows_left(images: &ImageStore) -> Option<usize> {
    images.max_rows.map(|max| max.saturating_sub(images.rows_read).saturating_add(1))
}

/// Receives the pages of a report as they are finished, so a long report never has to be
/// held in memory whole.
pub trait PageSink {
    /// Whether [`PageSink::late`] can add to a page after it was delivered.
    fn accepts_late(&self) -> bool {
        false
    }

    /// Whether texts should come with what spreadsheet and text exporters need (their
    /// [`CellInfo`]). A sink that only draws can say no and save that work.
    fn wants_cells(&self) -> bool {
        true
    }

    /// The next page of the document.
    fn page(&mut self, page: PrintPage, fonts: &FontSet) -> Result<()>;

    /// The next strip, `height` points tall, of the one page of a report filled without
    /// pagination (see [`crate::pagination`]). Only the crate's own sinks are given strips.
    #[doc(hidden)]
    fn strip(&mut self, page: PrintPage, _height: f32, fonts: &FontSet) -> Result<()> {
        self.page(page, fonts)
    }

    /// A value computed after its page was delivered ("page 3 of 240"), drawn on top of
    /// page number `page` (from 0). Only called when [`PageSink::accepts_late`] is true.
    fn late(&mut self, _page: usize, _item: PrintItem, _fonts: &FontSet) -> Result<()> {
        Ok(())
    }
}

/// How much was filled.
#[derive(Debug, Clone, Copy, Default)]
pub struct FillStats {
    pub pages: usize,
    pub rows: usize,
}

/// Whether `item` may draw inside the box `b` (`x0, y0, x1, y1`). True when unsure.
fn may_touch(item: &PrintItem, b: [f32; 4]) -> bool {
    let hit = |x: f32, y: f32, w: f32, h: f32| x < b[2] && x + w > b[0] && y < b[3] && y + h > b[1];
    match item {
        PrintItem::Element(_) | PrintItem::Link(_) => false,
        PrintItem::Cell(info, _) => hit(info.x, info.y, info.w, info.h),
        PrintItem::Group(items) | PrintItem::Paragraphs(_, items) => items.iter().any(|i| may_touch(i, b)),
        PrintItem::Rect { x, y, w, h, fill, stroke, .. } => match (fill, stroke) {
            (Some(_), _) => hit(*x, *y, *w, *h),
            (None, Some(pen)) => {
                // Only the outline is drawn.
                let t = pen.width / 2.0 + 0.5;
                hit(x - t, y - t, w + 2.0 * t, 2.0 * t)
                    || hit(x - t, y + h - t, w + 2.0 * t, 2.0 * t)
                    || hit(x - t, y - t, 2.0 * t, h + 2.0 * t)
                    || hit(x + w - t, y - t, 2.0 * t, h + 2.0 * t)
            }
            (None, None) => false,
        },
        PrintItem::Ellipse { x, y, w, h, .. } | PrintItem::Image { x, y, w, h, .. } => hit(*x, *y, *w, *h),
        PrintItem::Line { x1, y1, x2, y2, pen } => {
            let t = pen.width / 2.0 + 0.5;
            hit(x1.min(*x2) - t, y1.min(*y2) - t, (x1 - x2).abs() + 2.0 * t, (y1 - y2).abs() + 2.0 * t)
        }
        PrintItem::Text(t) => t.lines.iter().any(|l| hit(l.x, l.baseline - t.size, l.width, t.size * 1.5)),
        PrintItem::Path { .. } | PrintItem::Transform(..) | PrintItem::Shapes { .. } => true,
    }
}

/// Whether nothing drawn after a waiting element touches its box, so that drawing it last
/// gives the same page.
fn stands_alone(items: &[PrintItem], p: &Pending) -> bool {
    let d = &p.text;
    let b = [d.x, d.y, d.x + d.w, d.y + d.h];
    !items[p.item + 1..].iter().any(|i| may_touch(i, b))
}

// ---------------------------------------------------------------------------
// Band layout

/// What a deferred element draws.
#[derive(Debug, Clone)]
enum Deferred {
    Text(Box<TextElement>),
    Chart(Box<crate::chart::ChartElement>),
    /// One of a table's or subreport's own, on a page before its last (see [`Settle`]).
    Content(Box<FromLastFill>),
}

/// A text field or chart whose value is computed later (evaluationTime other than Now).
#[derive(Debug, Clone)]
struct DeferredText {
    what: Deferred,
    /// The paragraph settings of a text (see [`FontSet::enter_paragraph`]).
    paragraph: Option<Arc<crate::paragraph::Paragraph>>,
    forecolor: Color,
    /// Background of an opaque text element (for exporters).
    back: Option<Color>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    time: EvaluationTime,
    group: Option<String>,
    /// For `evaluationTime="Auto"`: what the element still waits for.
    auto: Option<Box<Auto>>,
    /// What the text is in a tagged PDF (a heading).
    tag: Option<Tag>,
    /// What the text asks of the Office exports.
    hints: Option<Arc<crate::office::ElementHints>>,
    /// The text is part of a row of data (see [`crate::print::mark_data`]).
    data: bool,
    /// A text field with style property expressions evaluated with its value: the element (see
    /// [`later_style`]), whose background and borders are drawn then too, and which of the three
    /// this item draws.
    styled: Option<Box<(Element, StyledPart)>>,
}

/// What an item of a text field styled when its value is evaluated draws: the text field is
/// three items, as one evaluated with its band is, so that exporters other than PDF find its
/// text where they find the others.
#[derive(Debug, Clone, Copy, PartialEq)]
enum StyledPart {
    Background,
    Text,
    Borders,
}

/// A text field with `evaluationTime="Auto"`: each variable of its expression is read at the
/// moment its own reset type names (a group's total when the group ends, the report's when
/// the report ends), and everything else as it was when the element was laid out. That is
/// what makes "this group's share of the grand total" one expression.
#[derive(Debug, Clone)]
struct Auto {
    record: Option<Record>,
    vars: Vec<VarState>,
    /// The moments still to come, each with the variables it brings.
    waits: Vec<(EvaluationTime, Option<String>, Vec<usize>)>,
}

#[derive(Debug)]
struct Laid {
    item: PrintItem,
    deferred: Option<DeferredText>,
}

#[derive(Debug, Default)]
struct BandLayout {
    height: f32,
    items: Vec<Laid>,
    /// A page break or column break applied here (see [`Breaks`]): what is below it goes on the
    /// next page or column. Laid out without a room to be cut at, the band is only measured: as
    /// tall as it takes to reach the page's end, whatever is left of it.
    has_break: bool,
    /// The break is a page break: the columns after this one stay empty.
    page_break: bool,
    /// There is a break here, or in a subreport, where breaks do not apply (see [`Breaks::on`]).
    ignored_break: bool,
    /// The band has elements that JasperReports does not remember having printed when it asks
    /// them again whether they fit (see `asks_again`): a band that ends with only empty space
    /// below the page's end then starts a new page all the same.
    asks_again: bool,
    /// When the layout was cut at the available height: what still has to be printed, in the
    /// container's coordinates (not yet moved up), with expressions already evaluated.
    rest: Option<Vec<Element>>,
    /// The rest has elements printed again (`isPrintWhenDetailOverflows`): it keeps the
    /// container's top instead of moving up to its first element (JasperReports' `firstY` is 0
    /// then, JRFillElementContainer.prepareElements).
    rest_reprints: bool,
    /// Values printed by elements with isPrintRepeatedValues="false" (committed on emit).
    printed_values: Vec<(usize, String)>,
    /// Subreport return values: (variable, calculation, value), applied on emit.
    returns: Vec<Returned>,
    /// Refilled content whose last page this layout prints: settled on emit (see [`Settle`]).
    settled: Vec<Settled>,
    /// Laid out only to be measured, not to be printed: it is as tall as the layout, but the
    /// content of its subreports, tables and lists is left out.
    measured: bool,
    /// A page of a subreport or table has been printed with nothing on it (all it had moved to the
    /// next one with its group): the layout went on even where it has no items.
    turned: bool,
    /// The room the band needs to print here in one piece, when that is more than its height: a
    /// group in one of its subreports does not start with less left under it
    /// (`minHeightToStartNewPage`).
    needs: f32,
}

impl BandLayout {
    /// Whether nothing of the band went on this page.
    fn stuck(&self) -> bool {
        self.items.is_empty() && !self.turned
    }

    /// Whether all of the band goes in `space` points: it is not that tall, and no break ends
    /// the page in it.
    fn fits(&self, space: f32) -> bool {
        !self.has_break && self.height.max(self.needs) <= space + 1e-3
    }
}

/// A copy of `el` that will not be evaluated again: print conditions are dropped and a text
/// field becomes the given (already formatted) text.
fn freeze(el: &Element, text: Option<String>) -> Element {
    let mut e = el.clone();
    e.print_when = None;
    e.print_repeated_values = true;
    // The conditional variant is settled, but deferred properties still need their value.
    if text.is_some() || later_style(el).is_none() {
        e.conditional = None;
    }
    if let (ElementKind::Text(te), Some(t)) = (&mut e.kind, text) {
        te.content = TextContent::Static(t);
    }
    e
}

/// What a placeholder for an element already printed in full is (see [`placeholder`]).
const PLACEHOLDER: &str = "\u{0}Placeholder";

/// An element already printed in full where its band continues, kept only for its designed
/// place in its element group: never printed, and not where the continuation starts.
fn placeholder(el: &Element) -> Element {
    Element {
        key: el.key.clone(),
        x: el.x,
        y: el.y,
        width: el.width,
        height: el.height,
        position_type: PositionType::Fix,
        stretch_type: StretchType::NoStretch,
        mode: Mode::Transparent,
        forecolor: el.forecolor,
        backcolor: el.backcolor,
        print_when: Some(Expr::Lit(Value::Bool(false))),
        remove_line_when_blank: false,
        print_when_detail_overflows: false,
        print_repeated_values: true,
        print_in_first_whole_band: false,
        print_when_group_changes: None,
        conditional: None,
        tag: None,
        link: None,
        hints: None,
        kind: ElementKind::Unsupported(PLACEHOLDER.to_string()),
    }
}

fn is_placeholder(el: &Element) -> bool {
    matches!(&el.kind, ElementKind::Unsupported(what) if what == PLACEHOLDER)
}

// A continuation keeps the frame's declared height, but a child moved up on a page
// break keeps its original distance to the bottom. Carry the shift between pages
// with the pending elements, not as another child to measure or print.
const FRAME_SHIFT: &str = "\u{0}FrameShift";

fn fixed_frame_content(el: &Element) -> bool {
    matches!(el.kind, ElementKind::Text(_) | ElementKind::Frame { .. })
        && matches!(el.position_type, PositionType::Fix | PositionType::FixRelativeToTop)
        && el.stretch_type == StretchType::NoStretch
        && !el.print_when_detail_overflows
}

fn frame_children(elements: &[Element]) -> (&[Element], f32) {
    match elements.split_last() {
        Some((last, rest)) if matches!(&last.kind, ElementKind::Unsupported(name) if name == FRAME_SHIFT) => (rest, last.height),
        _ => (elements, 0.0),
    }
}

/// Moves elements up so the first one starts at the top; returns the offset removed.
fn move_to_top(elements: &mut [Element]) -> f32 {
    let first = elements.iter().filter(|e| !is_placeholder(e)).map(|e| e.y).fold(f32::INFINITY, f32::min);
    if !first.is_finite() {
        return 0.0;
    }
    for e in elements.iter_mut() {
        e.y -= first;
    }
    first
}

pub(crate) fn translate(item: &mut PrintItem, dx: f32, dy: f32) {
    match item {
        PrintItem::Cell(info, inner) => {
            let info = Arc::make_mut(info);
            info.x += dx;
            info.y += dy;
            translate(inner, dx, dy);
        }
        PrintItem::Group(items) | PrintItem::Paragraphs(_, items) => {
            for i in items {
                translate(i, dx, dy);
            }
        }
        PrintItem::Element(info) => {
            let info = Arc::make_mut(info);
            info.x += dx;
            info.y += dy;
        }
        PrintItem::Link(info) => {
            let info = Arc::make_mut(info);
            info.x += dx;
            info.y += dy;
        }
        PrintItem::Path { ops, .. } => {
            let (dx, dy) = (dx as f64, dy as f64);
            *ops = Arc::new(
                ops.iter()
                    .map(|op| match *op {
                        PathOp::Move(a, b) => PathOp::Move(a + dx, b + dy),
                        PathOp::Line(a, b) => PathOp::Line(a + dx, b + dy),
                        PathOp::Quad(a, b, c, d) => PathOp::Quad(a + dx, b + dy, c + dx, d + dy),
                        PathOp::Cubic(a, b, c, d, e, f) => PathOp::Cubic(a + dx, b + dy, c + dx, d + dy, e + dx, f + dy),
                        PathOp::Close => PathOp::Close,
                    })
                    .collect(),
            );
        }
        PrintItem::Transform(m, items) => {
            // Move the local drawing and its anchor together: M' = T(d) · M · T(-d).
            let [a, b, c, d, _, _] = *m;
            m[4] += dx - (a * dx + c * dy);
            m[5] += dy - (b * dx + d * dy);
            for i in items {
                translate(i, dx, dy);
            }
        }
        PrintItem::Rect { x, y, .. } | PrintItem::Ellipse { x, y, .. } | PrintItem::Shapes { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        PrintItem::Image { x, y, clip, .. } => {
            *x += dx;
            *y += dy;
            if let Some(c) = clip {
                c[0] += dx;
                c[1] += dy;
            }
        }
        PrintItem::Line { x1, y1, x2, y2, .. } => {
            *x1 += dx;
            *x2 += dx;
            *y1 += dy;
            *y2 += dy;
        }
        PrintItem::Text(t) => {
            for l in &mut t.lines {
                l.x += dx;
                l.baseline += dy;
            }
        }
    }
}

/// The rows of the report added to its crosstabs so far, with the report's variables as they
/// were once each row was added, the way JasperReports adds each row to a crosstab's dataset
/// while it fills the report (see [`Filler::take_row`]).
#[derive(Default)]
struct TakenRows {
    /// Whether rows are kept for crosstabs (the report has one over its own rows).
    on: bool,
    /// The variables after each row, by `Filler::var_index`: row `i` of `Rows::seen`.
    vars: Vec<Box<[Value]>>,
    /// Where each group of the report (by index), the page and the column last started, as
    /// the number of rows taken by then: a crosstab reset with one takes in the rows after.
    groups: Vec<usize>,
    page: usize,
    column: usize,
}

/// What a crosstab over the report's rows reads: the rows and the variables taken so far.
#[derive(Clone, Copy)]
struct Taken<'a> {
    records: &'a [Row<'a>],
    rows: &'a TakenRows,
    var_index: &'a HashMap<String, usize>,
}

struct LayoutEnv<'a> {
    fonts: &'a mut FontSet,
    /// How each frame with style properties looked the first time, by its properties and
    /// conditional-style variant (see `layout_elements`).
    frame_styles: &'a mut HashMap<String, StyledParts>,
    images: &'a mut ImageStore,
    /// Last value printed by each element with isPrintRepeatedValues="false".
    repeated: &'a HashMap<usize, String>,
    /// Nothing but page/column headers has been printed on this page yet.
    first_on_page: bool,
    /// Groups that changed with the current record.
    changed_groups: &'a [String],
    env: &'a EvalEnv<'a>,
    scope: &'a dyn Scope,
    /// Chart datasets collected so far.
    charts: &'a HashMap<usize, crate::chart::DataState>,
    /// The report being filled and the rows its crosstabs have taken in so far (crosstabs over
    /// the report's data).
    report: &'a Report,
    records: Taken<'a>,
    /// The least height the band being laid out may end with (the row of a horizontal list
    /// it shares with taller ones). Only for that band, not for what is inside it.
    min_height: f32,
    /// Tables, lists and subreports split where they are even when their own height does not
    /// fit: the band is on a page that has nothing else on it, where moving them gains nothing.
    split_tall: bool,
    /// The band never grows past the height it is laid out in (a page footer): its texts stretch
    /// only over the lines that fit there and what does not fit is dropped, not continued
    /// (JasperReports fills it with overflow not allowed: `JRFillBand.fill()`).
    fixed: bool,
    /// Laid out only to be measured: the content of subreports, tables and lists is left out
    /// (see [`BandLayout::measured`]).
    measure: bool,
    /// What `<break>` elements do.
    breaks: Breaks,
}

/// What the `<break>` elements of the band being laid out do (JRFillBreak.prepare): one takes
/// all the room left below it, so that what is under it goes on the next page or column. At the
/// top of a page (or of a column, for a column break), with nothing printed yet, it does nothing.
#[derive(Debug, Clone, Copy, Default)]
struct Breaks {
    /// Breaks apply: not in headers and footers, nor in a report without pages.
    on: bool,
    /// No band of the body is on the page yet, or on the column.
    page_top: bool,
    column_top: bool,
    /// What is being laid out is inside an element of the band (a frame), and whether an
    /// element of the band is printed above that one.
    nested: bool,
    above: bool,
}

/// Evaluates a chart's title, axis labels and range limits.
fn chart_texts(ch: &crate::chart::ChartElement, scope: &dyn Scope, env: &EvalEnv) -> Result<crate::chart::ChartTexts> {
    let s = |e: &Option<Expr>| -> Result<Option<String>> {
        Ok(match e {
            Some(e) => match eval(e, scope, env)? {
                Value::Null => None,
                v => Some(v.to_java_string()),
            },
            None => None,
        })
    };
    let n = |e: &Option<Expr>| -> Result<Option<f64>> {
        Ok(match e {
            Some(e) => eval(e, scope, env)?.as_f64(),
            None => None,
        })
    };
    let pair = |a: &Option<Expr>, b: &Option<Expr>| -> Result<Option<(f64, f64)>> {
        Ok(match (n(a)?, n(b)?) {
            (Some(lo), Some(hi)) => Some((lo, hi)),
            _ => None,
        })
    };
    let (dial, intervals) = match &ch.dial {
        Some(d) => (pair(&d.low, &d.high)?, d.intervals.iter().map(|i| pair(&i.low, &i.high)).collect::<Result<Vec<_>>>()?),
        None => (None, Vec::new()),
    };
    Ok(crate::chart::ChartTexts {
        title: s(&ch.title)?,
        subtitle: s(&ch.subtitle)?,
        category_label: s(&ch.category_axis_label)?,
        value_label: s(&ch.value_axis_label)?,
        value_min: n(&ch.value_min)?,
        value_max: n(&ch.value_max)?,
        dial,
        intervals,
        axes: ch.axes.iter().map(|(_, a)| chart_texts(a, scope, env)).collect::<Result<Vec<_>>>()?,
    })
}

/// What a chart shows, in words (its `hyperlinkTooltipExpression`), evaluated.
fn chart_alt(ch: &crate::chart::ChartElement, scope: &dyn Scope, env: &EvalEnv) -> Result<Option<String>> {
    Ok(match crate::chart::alt_expr(ch) {
        Some(e) => match eval(e, scope, env)? {
            Value::Null => None,
            v => Some(v.to_java_string()),
        },
        None => None,
    })
}

/// A chart whose dataset runs on a subdataset: the rows of the run are filled into the
/// chart's dataset, as JasperReports does, by filling a report made over the subdataset whose
/// summary is the chart.
#[allow(clippy::too_many_arguments)]
fn chart_over_run(
    ch: &crate::chart::ChartElement,
    run: &DatasetRun,
    scope: &dyn Scope,
    env: &EvalEnv,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Result<Vec<PrintItem>> {
    let mut inner = ch.clone();
    inner.dataset.run = None;
    inner.evaluation_time = EvaluationTime::Now;
    inner.evaluation_group = None;
    let report = crate::table::chart_report(inner, run, w, h);
    let (params, records) = run_inputs(run, &report, scope, env, "chart", images)?;
    if images.depth >= MAX_SUBREPORT_DEPTH {
        return Err(Error::Unsupported(format!("chart: nested more than {MAX_SUBREPORT_DEPTH} levels")));
    }
    check_time(images)?;
    images.runs += 1;
    let inner_env = EvalEnv { locale: env.locale, groovy: report.language == Language::Groovy, now: env.now };
    images.depth += 1;
    let filled = fill_flow(&report, &records, params, fonts, images, &inner_env, false);
    images.depth -= 1;
    let mut out = Vec::new();
    let mut top = y;
    for seg in filled?.segments {
        for item in seg.items {
            let mut item = item;
            translate(&mut item, x, top);
            out.push(item);
        }
        top += seg.height;
    }
    Ok(out)
}

/// Charts in a list of elements (frames included).
fn collect_charts<'a>(elements: &'a [Element], out: &mut Vec<&'a crate::chart::ChartElement>) {
    for el in elements {
        match &el.kind {
            ElementKind::Chart(c) => {
                out.push(c);
                // The charts of a multiple axis chart collect their own data.
                out.extend(c.axes.iter().map(|(_, a)| a));
            }
            ElementKind::Frame { children, .. } => collect_charts(children, out),
            _ => {}
        }
    }
}

/// Evaluates the text displayed by a text element.
/// The text of a text element, with the number behind it and its pattern (for exporters).
#[derive(Debug, Clone, Default)]
struct TextValue {
    text: String,
    number: Option<f64>,
    pattern: Option<String>,
}

/// Whether an exporter may read a date back from a text with the `pattern` that wrote it. It
/// reads the years as Gregorian ones, so in a locale of the Buddhist calendar only a pattern
/// that writes the same in both will do: a time of day, or a date without its year.
fn reads_back(pattern: &str, locale: &crate::format::Locale) -> bool {
    let day = Value::Date(chrono::NaiveDateTime::default());
    !locale.is_buddhist() || format_value(&day, Some(pattern), locale) == format_value(&day, Some(pattern), locale.gregorian())
}

fn text_value_full(content: &TextContent, scope: &dyn Scope, env: &EvalEnv) -> Result<TextValue> {
    match content {
        TextContent::Static(s) => Ok(TextValue { text: s.clone(), ..Default::default() }),
        TextContent::Expression { expr, pattern, pattern_expr, blank_when_null, .. } => {
            let value = match expr {
                Some(e) => eval(e, scope, env)?,
                None => Value::Null,
            };
            if value.is_null() {
                // Jasper prints the literal text "null" unless isBlankWhenNull is set.
                let text = if *blank_when_null { String::new() } else { "null".to_string() };
                return Ok(TextValue { text, ..Default::default() });
            }
            let pattern = match pattern_expr {
                Some(pe) => Some(eval(pe, scope, env)?.to_java_string()),
                None => pattern.clone(),
            };
            let number = value.as_f64();
            let text = format_value(&value, pattern.as_deref(), env.locale);
            let pattern = pattern.filter(|p| number.is_some() || reads_back(p, env.locale));
            Ok(TextValue { text, number, pattern })
        }
    }
}

/// Whether a text has no characters to lay out once its markup is read: the empty text (and
/// null with `isBlankWhenNull`), styled markup such as `<style isBold="true"></style>`, HTML
/// such as `<b></b>` or a lone `<br/>`. JasperReports measures nothing for such a text
/// (`JRFillTextElement.chopTextElement` returns when the text ends where it starts), so a
/// stretching one keeps its designed height instead of growing to one line's.
fn no_characters(te: &TextElement, color: Color, text: &str) -> bool {
    text.is_empty()
        || (te.markup != crate::rich::Markup::None && crate::rich::parse(text, &run_style(te, color), te.markup).text.is_empty())
}

/// A text item with what it is in a tagged PDF (a heading), when its element says so.
fn tagged(mut item: PrintItem, tag: Option<Tag>) -> PrintItem {
    if let (Some(_), PrintItem::Cell(info, _)) = (tag, &mut item) {
        Arc::make_mut(info).tag = tag;
    }
    item
}

/// A text item with what its element asks of the Office exports, its formula evaluated now.
fn hinted(
    mut item: PrintItem,
    hints: Option<&crate::office::ElementHints>,
    scope: &dyn Scope,
    env: &EvalEnv,
) -> Result<PrintItem> {
    let Some(hints) = hints else { return Ok(item) };
    let mut cell = hints.fixed.clone();
    if let Some(e) = hints.formula() {
        cell.formula = match eval(e, scope, env)? {
            Value::Null => None,
            v => crate::office::evaluated(cell.formula.as_deref(), &v.to_java_string()),
        };
    }
    if let PrintItem::Cell(info, _) = &mut item {
        Arc::make_mut(info).hints = Some(Arc::new(cell));
    }
    Ok(item)
}

/// Wraps the item drawing a text element with what non-PDF exporters need. `printed` is the
/// text the cell keeps when [`text_item_with_cell`] already has it.
#[allow(clippy::too_many_arguments)]
fn cell_item(
    fonts: &mut FontSet,
    te: &TextElement,
    color: Color,
    back: Option<Color>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    value: &TextValue,
    drawn: PrintItem,
    printed: Option<String>,
) -> PrintItem {
    let (text, runs) = match printed {
        Some(text) => (text, Vec::new()),
        None => printed_text(fonts, te, color, w, h, &value.text),
    };
    let info = CellInfo {
        tag: None,
        x,
        y,
        w,
        h,
        text,
        runs,
        number: value.number,
        pattern: value.pattern.clone(),
        font: te.style.font.clone(),
        color,
        back,
        halign: te.style.halign,
        valign: te.style.valign,
        rotation: te.style.rotation,
        boxed: te.boxed,
        field: te.field.as_deref().map(|f| Arc::new(f.clone())),
        hints: None,
    };
    let mut drawn = drawn;
    // The paragraph properties the DOCX and ODT exporters write, kept with the lines.
    let paragraph = fonts.paragraph(te);
    if paragraph.is_some() || te.style.line_spacing != crate::model::LineSpacing::Single {
        let p = Arc::new(crate::paragraph::TextParagraph {
            paragraph: paragraph.map(|p| (*p).clone()).unwrap_or_default(),
            line_spacing: te.style.line_spacing,
        });
        crate::print::set_text_paragraph(&mut drawn, &p);
    }
    PrintItem::Cell(Arc::new(info), Box::new(drawn))
}

/// The height, padding included, of the lines of `text` that fit in an element `h` points tall
/// and `w` wide: what a stretching text takes in a band that does not grow.
fn fitted_height(fonts: &mut FontSet, te: &TextElement, color: Color, w: f32, text: &str, h: f32) -> f32 {
    let p = te.boxed.padding;
    let room = h - p.top - p.bottom;
    let lines = match text_form(fonts, te, color, text) {
        TextForm::Styled(st) => crate::rich::height_that_fits_in(&st, fonts, te, w, room),
        TextForm::Plain(te) => {
            let hyphenator = fonts.hyphenator();
            let before = if text.is_empty() { 0.0 } else { fonts.spacing_before(&te) };
            let face_id = fonts.resolve(&te.style.font);
            let face = fonts.face(face_id);
            let cw = (w - p.left - p.right).max(0.0);
            let broken = break_lines_hyphenated(text, face, te.style.font.size, cw, Measure::Fill, hyphenator);
            let vm = vertical_metrics(face, te.style.font.size, te.style.line_spacing);
            spaced_block(&vm, before, vm.lines_that_fit(room - before).min(broken.len()))
        }
    };
    lines + p.top + p.bottom
}

/// The height of `n` lines of a text in one font, with the room `before` its first line
/// (`spacingBefore`): JasperReports adds it to the first line it measures.
fn spaced_block(vm: &crate::text::VerticalMetrics, before: f32, n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        before + vm.block_height(n)
    }
}

/// The part of a text that fits its box, as JasperReports keeps it in the printed element (a
/// text that does not fit is cut after its last whole line). Styled and HTML text keep their
/// words; the markup becomes plain text.
fn printed_text(
    fonts: &mut FontSet,
    te: &TextElement,
    color: Color,
    w: f32,
    h: f32,
    text: &str,
) -> (String, Vec<crate::rich::Run>) {
    let (w, h) = match te.style.rotation {
        Rotation::Left | Rotation::Right => (h, w),
        _ => (w, h),
    };
    let p = te.boxed.padding;
    let (cw, ch) = ((w - p.left - p.right).max(0.0), h - p.top - p.bottom);
    let te = match text_form(fonts, te, color, text) {
        TextForm::Plain(te) => te,
        TextForm::Styled(st) => {
            let (k, total, rest) = crate::rich::lines_that_fit_in(&st, fonts, te, w, ch);
            let mut out = st.text;
            // A lone line break is one line high (see `layout_elements`): it fits whole.
            if k < total && out != "\n" {
                out.truncate(rest);
                if out.ends_with('\n') {
                    out.pop();
                }
            }
            if te.markup == crate::rich::Markup::None {
                // Plain text in more than one font is still plain text to other exporters.
                return (out, Vec::new());
            }
            // Other exporters name the fonts the markup names (a font set, not its families).
            let runs =
                if fonts.resolves_fonts() { crate::rich::parse(text, &run_style(te, color), te.markup).runs } else { st.runs };
            let runs = runs
                .into_iter()
                .filter(|r| r.start < out.len() && r.end > r.start)
                .map(|mut r| {
                    r.end = r.end.min(out.len());
                    r
                })
                .collect();
            return crate::rich::export_lists(out, runs, &st.paras);
        }
    };
    let te = &*te;
    let hyphenator = fonts.hyphenator();
    let before = fonts.spacing_before(te);
    let face_id = fonts.resolve(&te.style.font);
    let face = fonts.face(face_id);
    let lines = break_lines_hyphenated(text, face, te.style.font.size, cw, Measure::Fill, hyphenator);
    (printed_plain_text(te, face, text, &lines, cw, ch - before), Vec::new())
}

/// [`printed_text`] of a text in one font, from its fill-time `lines` in a box `cw` by `ch`
/// inside the padding (less the text's `spacingBefore`).
fn printed_plain_text(
    te: &TextElement,
    face: &crate::fonts::FaceData,
    text: &str,
    lines: &[crate::text::Line],
    cw: f32,
    ch: f32,
) -> String {
    if te.truncate.keep_full {
        return text.to_string();
    }
    let size = te.style.font.size;
    let vm = vertical_metrics(face, size, te.style.line_spacing);
    let fit = vm.lines_that_fit(ch).min(lines.len());
    let cut = if fit < lines.len() { cut_text(text, lines, fit, face, size, cw, &te.truncate) } else { None };
    match lines.get(fit) {
        _ if cut.is_some() => cut.unwrap_or_default(),
        // Jasper keeps the spaces the last line ends with, and the line break too when the
        // rest of the text goes on to the next page.
        Some(next) => {
            let normalized = crate::text::normalize(text);
            let head = &normalized[..next.start];
            if te.stretch { head } else { head.strip_suffix('\n').unwrap_or(head) }.to_string()
        }
        None => text.to_string(),
    }
}

/// What JasperReports keeps of a text cut after `fit` of its fill `lines` when the element
/// asks for more than the default cut after the last whole line: the last line filled up to
/// the last character that fits (`truncate.at.char`), and a suffix that takes the place of
/// the last words or characters it needs room for (`truncate.suffix`). `None`: the default.
fn cut_text(
    text: &str,
    lines: &[crate::text::Line],
    fit: usize,
    face: &crate::fonts::FaceData,
    size: f32,
    cw: f32,
    t: &crate::model::Truncate,
) -> Option<String> {
    if !t.at_char && t.suffix.is_none() {
        return None;
    }
    let normalized = crate::text::normalize(text);
    if fit == 0 {
        return Some(t.suffix.clone().unwrap_or_default());
    }
    let start = lines[fit - 1].start;
    let mut end = lines.get(fit).map(|l| l.start).unwrap_or(normalized.len());
    if normalized[..end].ends_with('\n') {
        end -= 1;
    }
    let paragraph_end = normalized[start..].find('\n').map(|i| start + i).unwrap_or(normalized.len());
    let fits = |s: &str| face.fill_width(s, size) <= cw + 1e-3;
    if t.at_char {
        let from = end;
        for (i, c) in normalized[from..paragraph_end].char_indices() {
            let next = from + i + c.len_utf8();
            if !fits(&normalized[start..next]) {
                break;
            }
            end = next;
        }
        end = end.max(lines[fit - 1].start);
    }
    let suffix = t.suffix.as_deref().unwrap_or("");
    if !suffix.is_empty() {
        while end > start && !fits(&format!("{}{suffix}", &normalized[start..end])) {
            if t.at_char {
                end = normalized[..end].char_indices().next_back().map(|(i, _)| i).unwrap_or(start).max(start);
            } else {
                // Drop the last word, keeping the space before it.
                let units = crate::text::java_units(&normalized[start..end]);
                let last = units.last().map(|u| u.len()).unwrap_or(end - start);
                end -= last;
            }
        }
    }
    Some(format!("{}{suffix}", &normalized[..end]))
}

/// The base style of a text element's runs.
fn run_style(te: &TextElement, color: Color) -> crate::rich::RunStyle {
    crate::rich::RunStyle { font: te.style.font.clone(), color, back: None, script: crate::rich::Script::Normal }
}

/// Lays out text inside a box, returning what to draw and the height the text needs.
#[allow(clippy::too_many_arguments)]
fn text_item(
    fonts: &mut FontSet,
    te: &TextElement,
    color: Color,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: &str,
    clip: bool,
) -> (PrintItem, f32) {
    if te.style.rotation != Rotation::None {
        // Lay the text out in the rotated box at the origin, then turn it into place, like
        // JasperReports' PDF exporter (padding turns with the text).
        let mut r = te.clone();
        r.style.rotation = Rotation::None;
        let p = te.boxed.padding;
        // The rotated box is laid out with its top-left corner on the anchor, a corner of the
        // element, and turned around that point (the same transform Jasper writes).
        let (lw, lh, (ax, ay), m) = match te.style.rotation {
            Rotation::Left => {
                r.boxed.padding = Padding { top: p.left, left: p.bottom, bottom: p.right, right: p.top };
                let (ax, ay) = (x, y + h);
                (h, w, (ax, ay), [0.0, -1.0, 1.0, 0.0, ax - ay, ay + ax])
            }
            Rotation::Right => {
                r.boxed.padding = Padding { top: p.right, right: p.bottom, bottom: p.left, left: p.top };
                let (ax, ay) = (x + w, y);
                (h, w, (ax, ay), [0.0, 1.0, -1.0, 0.0, ax + ay, ay - ax])
            }
            _ => {
                r.boxed.padding = Padding { top: p.bottom, bottom: p.top, left: p.right, right: p.left };
                let (ax, ay) = (x + w, y + h);
                (w, h, (ax, ay), [-1.0, 0.0, 0.0, -1.0, 2.0 * ax, 2.0 * ay])
            }
        };
        let (item, _) = text_item(fonts, &r, color, ax, ay, lw, lh, text, clip);
        // Rotated text does not stretch the element.
        return (PrintItem::Transform(m, vec![item]), h);
    }
    match text_form(fonts, te, color, text) {
        TextForm::Styled(st) => crate::rich::layout(fonts, te, &st, x, y, w, h, clip),
        TextForm::Plain(te) => {
            let (t, needed, _) = plain_text_item(fonts, &te, color, x, y, w, h, text, clip);
            (PrintItem::Text(t), needed)
        }
    }
}

/// [`text_item`] (clipped to its box) for an element whose cell is wanted too, with the text
/// the cell keeps ([`printed_text`]) when that comes from the same layout: for plain text that
/// is not rotated, [`printed_text`] breaks the text with the same font, size, box and
/// hyphenation as the fill-time lines laid out for drawing, so those lines are used instead of
/// being broken again (and `text_form` is not run twice). `None`: [`cell_item`] works it out.
#[allow(clippy::too_many_arguments)]
fn text_item_with_cell(
    fonts: &mut FontSet,
    te: &TextElement,
    color: Color,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: &str,
) -> (PrintItem, Option<String>) {
    if te.style.rotation != Rotation::None {
        return (text_item(fonts, te, color, x, y, w, h, text, true).0, None);
    }
    match text_form(fonts, te, color, text) {
        TextForm::Styled(st) => (crate::rich::layout(fonts, te, &st, x, y, w, h, true).0, None),
        TextForm::Plain(te) => {
            let (t, _, fill_lines) = plain_text_item(fonts, &te, color, x, y, w, h, text, true);
            let p = te.boxed.padding;
            let (cw, ch) = ((w - p.left - p.right).max(0.0), h - p.top - p.bottom - fonts.spacing_before(&te));
            // The face the text was laid out in (`plain_text_item` resolves the element's font).
            let printed = printed_plain_text(&te, fonts.face(t.face), text, &fill_lines, cw, ch);
            (PrintItem::Text(t), Some(printed))
        }
    }
}

/// How a text element's text is laid out: in its font alone, or as styled runs. Short-lived,
/// on the stack: the element is copied only when its font changes, which is rare.
#[allow(clippy::large_enum_variant)]
enum TextForm<'a> {
    /// In one font: the element's, or the one family of its font set (or fallback) that has
    /// every character.
    Plain(std::borrow::Cow<'a, TextElement>),
    /// Styled or HTML markup, or a text drawn in more than one font (font sets, fallback).
    Styled(crate::rich::StyledText),
}

fn text_form<'a>(fonts: &mut FontSet, te: &'a TextElement, color: Color, text: &str) -> TextForm<'a> {
    if te.markup != crate::rich::Markup::None {
        let mut st = crate::rich::parse(text, &run_style(te, color), te.markup);
        st.resolve_fonts(fonts);
        return TextForm::Styled(st);
    }
    if text.contains('\t') || fonts.paragraph(te).is_some_and(|p| p.lays_out()) {
        // Tab stops and indents are laid out by the styled text engine, a run of one style.
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut st = crate::rich::StyledText::plain(&text, &run_style(te, color));
        st.resolve_fonts(fonts);
        return TextForm::Styled(st);
    }
    let normalized = crate::text::normalize(text);
    match fonts.fallback_runs(&te.style.font, &normalized) {
        None => TextForm::Plain(std::borrow::Cow::Borrowed(te)),
        Some(runs) if runs.len() == 1 => {
            let mut te = te.clone();
            te.style.font.name = runs[0].2.clone();
            TextForm::Plain(std::borrow::Cow::Owned(te))
        }
        Some(runs) => {
            let base = run_style(te, color);
            let runs = runs
                .into_iter()
                .map(|(start, end, family)| {
                    let mut style = base.clone();
                    style.font.name = family;
                    crate::rich::Run { start, end, style }
                })
                .collect();
            TextForm::Styled(crate::rich::StyledText { text: normalized.into_owned(), runs, paras: Vec::new() })
        }
    }
}

/// The width of the widest line of `text` laid out in `te` `w` wide, and the height `te` needs
/// for it, padding included: what JasperReports measures while filling
/// (`JRFillTextElement.getTextWidth`, and the text height of `chopTextElement`). An empty text
/// is not measured: no width, no height.
fn text_extent(fonts: &mut FontSet, te: &TextElement, color: Color, w: f32, text: &str) -> (f32, f32) {
    if text.is_empty() {
        return (0.0, 0.0);
    }
    let p = te.boxed.padding;
    match text_form(fonts, te, color, text) {
        TextForm::Plain(te) => {
            let hyphenator = fonts.hyphenator();
            let before = fonts.spacing_before(&te);
            let id = fonts.resolve(&te.style.font);
            let face = fonts.face(id);
            let size = te.style.font.size;
            let lines = break_lines_hyphenated(text, face, size, (w - p.left - p.right).max(0.0), Measure::Fill, hyphenator);
            let vm = vertical_metrics(face, size, te.style.line_spacing);
            // A line's own width is the drawn one (iText's); filling measures with AWT's exact
            // advances (shaped text has them already).
            let width = |l: &crate::text::Line| {
                if crate::shape::needs_shaping(&l.text) {
                    l.width
                } else {
                    face.fill_width(&l.text, size)
                }
            };
            (lines.iter().map(width).fold(0.0, f32::max), p.top + p.bottom + spaced_block(&vm, before, lines.len()))
        }
        TextForm::Styled(_) => {
            let (item, needed) = text_item(fonts, te, color, 0.0, 0.0, w, f32::MAX, text, false);
            // The runs of a line share its baseline.
            fn lines(item: &PrintItem, out: &mut Vec<(f32, f32, f32)>) {
                match item {
                    PrintItem::Text(t) => out.extend(t.lines.iter().map(|l| (l.baseline, l.x, l.x + l.width))),
                    PrintItem::Group(items) | PrintItem::Paragraphs(_, items) | PrintItem::Transform(_, items) => {
                        items.iter().for_each(|i| lines(i, out))
                    }
                    PrintItem::Cell(_, item) => lines(item, out),
                    _ => {}
                }
            }
            let mut all = Vec::new();
            lines(&item, &mut all);
            let mut widest = 0.0f32;
            for &(baseline, ..) in &all {
                let on = all.iter().filter(|l| (l.0 - baseline).abs() < 1e-3);
                let (start, end) = on.fold((f32::INFINITY, f32::NEG_INFINITY), |(s, e), l| (s.min(l.1), e.max(l.2)));
                widest = widest.max(end - start);
            }
            (widest, needed)
        }
    }
}

/// Measures an icon label (a frame with [`crate::iconlabel::of`]) as JasperReports prepares it.
fn prepare_icon_label(
    le: &mut LayoutEnv,
    el: &Element,
    boxed: &BoxStyle,
    label: &Element,
    icon: &Element,
) -> Result<crate::iconlabel::Prepared> {
    // The text of each field; a field not printed (or evaluated later) measures nothing.
    fn field<'e>(le: &LayoutEnv, child: &'e Element) -> Result<(&'e TextElement, String)> {
        let ElementKind::Text(te) = &child.kind else { unreachable!("an icon label's fields are texts") };
        let visible = match &child.print_when {
            Some(e) => condition(&eval(e, le.scope, le.env)?, le.env)?,
            None => true,
        };
        let deferred = matches!(&te.content, TextContent::Expression { evaluation_time, .. }
            if !matches!(evaluation_time, EvaluationTime::Now | EvaluationTime::Band));
        let text = if visible && !deferred { text_value_full(&te.content, le.scope, le.env)?.text } else { String::new() };
        Ok((te, text))
    }
    let (label_te, label_text) = field(le, label)?;
    let (icon_te, icon_text) = field(le, icon)?;
    let fonts = &mut *le.fonts;
    let mut measure = |is_icon: bool, w: f32| {
        let (child, te, text) = if is_icon { (icon, icon_te, &icon_text) } else { (label, label_te, &label_text) };
        fonts.enter_paragraph(child);
        let (text_width, needed) = text_extent(fonts, te, child.forecolor, w, text);
        // A field that stretches is as tall as its text, in whole points, or as designed.
        let height = if te.stretch { child.height.max((needed - 1e-3).ceil()) } else { child.height };
        crate::iconlabel::Measured { text_width, height }
    };
    let pad = |te: &TextElement| te.boxed.padding.left + te.boxed.padding.right;
    let fields = crate::iconlabel::Fields {
        label_padding: pad(label_te),
        icon_padding: pad(icon_te),
        icon_font_size: icon_te.style.font.size,
        label_stretches: label_te.stretch,
    };
    Ok(crate::iconlabel::prepare(el.width, el.height, boxed.padding, f32::INFINITY, &fields, &mut measure))
}

/// The label and the icon of an icon label placed in its frame, `width` wide and finally
/// `height` tall.
fn icon_label_children(
    settings: crate::iconlabel::Settings,
    prepared: &crate::iconlabel::Prepared,
    boxed: &BoxStyle,
    label: &Element,
    icon: &Element,
    width: f32,
    height: f32,
) -> Vec<Element> {
    let placed = crate::iconlabel::place(settings, prepared, width, boxed.padding, height);
    let put = |e: &Element, [x, y, w, h]: [f32; 4]| {
        let mut e = e.clone();
        // Inside the frame's padding (exporters offset a frame's elements by it); the fields
        // do not stretch with the frame.
        (e.x, e.y, e.width, e.height) = (prepared.left + x, boxed.padding.top + y, w, h);
        e.stretch_type = StretchType::NoStretch;
        e.position_type = PositionType::Fix;
        e
    };
    let mut out = vec![put(label, placed.label)];
    out.extend(placed.icon.map(|b| put(icon, b)));
    out
}

#[allow(clippy::too_many_arguments)]
fn plain_text_item(
    fonts: &mut FontSet,
    te: &TextElement,
    color: Color,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: &str,
    clip: bool,
) -> (PrintText, f32, Vec<crate::text::Line>) {
    let face_id = fonts.resolve(&te.style.font);
    let face_arc = fonts.faces()[face_id].clone();
    let face = &*face_arc;
    let size = te.style.font.size;
    let p = te.boxed.padding;
    let (cx, cy, cw, ch) = (x + p.left, y + p.top, (w - p.left - p.right).max(0.0), h - p.top - p.bottom);
    // Like JasperReports: the fill-time measurement decides the height and where the text is
    // cut; the export-time measurement decides the drawn line breaks.
    let vm = vertical_metrics(face, size, te.style.line_spacing);
    let hyphenator = fonts.hyphenator();
    // `spacingBefore`: room above the first line, in the height and in what fits.
    let before = if text.is_empty() { 0.0 } else { fonts.spacing_before(te) };
    let fill_lines = break_lines_hyphenated(text, face, size, cw, Measure::Fill, hyphenator);
    let needed = p.top + p.bottom + spaced_block(&vm, before, fill_lines.len());
    let fit = if clip { vm.lines_that_fit(ch - before).min(fill_lines.len()) } else { fill_lines.len() };
    let rendered_text = if fit < fill_lines.len() {
        cut_text(text, &fill_lines, fit, face, size, cw, &te.truncate).unwrap_or_else(|| text_before_line(text, &fill_lines, fit))
    } else {
        text.to_string()
    };
    // Text JasperReports writes in a PDF standard font: iText breaks it again with that
    // font's widths.
    let standard = fonts.standard(&te.style.font, &rendered_text);
    let render = match standard {
        Some(st) => Measure::Standard(st.font),
        None => Measure::Render,
    };
    let mut lines = break_lines_hyphenated(&rendered_text, face, size, cw, render, hyphenator);
    if clip {
        lines.truncate(vm.lines_that_fit(ch - before));
    }
    // JasperReports keeps the height it measured when filling (the lines kept of the fill-time
    // layout), and its PDF exporter aligns the lines it lays out again in that height, spaced by
    // its average: when the two layouts break differently (a text measured in DejaVu Sans and
    // written in Helvetica, say), the drawn lines are not centred on the box.
    let block = spaced_block(&vm, before, fit);
    // The lines are spaced by the average of their own heights, the room before them aside
    // (`TextMeasuredState.getLineSpacingFactor`).
    let advance = vm.advance(fit);
    let voff = match te.style.valign {
        VAlign::Top => 0.0,
        VAlign::Middle => (ch - block) / 2.0,
        VAlign::Bottom => ch - block,
    };
    // Justified lines spread the leftover width over their spaces. The last line of a
    // paragraph keeps the spacing of the line before it (JasperReports 6 behaviour).
    let face_ref = fonts.face(face_id);
    // JasperReports puts the first baseline the font's line gap (leading) and its ascent below
    // the top.
    let leading = face_ref.line_gap * size / face_ref.units_per_em;
    let normalized = crate::text::normalize(&rendered_text);
    let starts: Vec<usize> = lines.iter().map(|l| l.start).collect();
    let print_lines_next_start = |_: &str, k: usize| starts.get(k + 1).copied();
    let starts_paragraph = |n: &str, start: usize| start == 0 || n.as_bytes().get(start - 1) == Some(&b'\n');
    let mut prev_spacing = 0.0f32;
    let mut print_lines = Vec::with_capacity(lines.len());
    // Text that starts a paragraph right to left runs right to left as a whole, as in
    // JasperReports; alignment stays where the element puts it (left is left).
    let complex = standard.is_none() && crate::shape::needs_shaping(&rendered_text);
    let rtl = complex && crate::shape::is_rtl(&rendered_text);
    for (k, mut l) in lines.into_iter().enumerate() {
        let shaped = if complex { crate::shape::line(face_ref, &l.text, rtl, size) } else { None };
        let shaped = shaped.map(|(glyphs, width)| {
            l.width = width;
            glyphs
        });
        let mut word_spacing = 0.0;
        if te.style.halign == HAlign::Justified {
            let ends_paragraph = match print_lines_next_start(&normalized, k) {
                Some(next) => normalized.as_bytes().get(next.wrapping_sub(1)) == Some(&b'\n'),
                None => true,
            };
            let spaces = l.text.matches(' ').count();
            // iText lets 40% of a trailing , . ; or : hang into the margin.
            let hanging = match l.text.chars().last().filter(|_| !rtl) {
                Some(c @ (',' | '.' | ';' | ':')) => match render {
                    Measure::Standard(font) => 0.4 * crate::standard::width(font, c.encode_utf8(&mut [0; 4]), size),
                    _ => 0.4 * face_ref.char_width(c, size),
                },
                _ => 0.0,
            };
            word_spacing = if !ends_paragraph && spaces > 0 {
                (cw - (l.width - hanging)) / spaces as f32
            } else if ends_paragraph && k > 0 && !starts_paragraph(&normalized, l.start) {
                prev_spacing
            } else {
                0.0
            };
            prev_spacing = word_spacing;
        }
        let spaces = l.text.matches(' ').count() as f32;
        let width = l.width + word_spacing * spaces;
        let lx = match te.style.halign {
            HAlign::Center => cx + (cw - l.width) / 2.0,
            HAlign::Right => cx + cw - l.width,
            // The last line of a justified right-to-left paragraph sits on the right.
            HAlign::Justified if rtl => cx + cw - width,
            _ => cx,
        };
        print_lines.push(PrintLine {
            x: lx,
            baseline: cy + voff + before + leading + vm.ascent + advance * k as f32,
            width,
            word_spacing,
            text: l.text,
            shaped,
            paragraph: None,
            data: false,
        });
    }
    let f = &te.style.font;
    let halign = te.style.halign;
    (
        PrintText { face: face_id, size, color, underline: f.underline, strike: f.strike, lines: print_lines, standard, halign },
        needed,
        fill_lines,
    )
}

/// Whether JasperReports prints the element's content in a frame (tables and lists do,
/// subreports do not).
fn is_framed(kind: &ElementKind) -> bool {
    match kind {
        ElementKind::Table(_) | ElementKind::List(_) => true,
        ElementKind::Content { framed, .. } => *framed,
        _ => false,
    }
}

/// Starts the items of a non-text element with its marker for spreadsheet exporters; close it
/// with [`close_mark`] once its items are pushed.
#[allow(clippy::too_many_arguments)]
fn open_mark(out: &mut Vec<Laid>, el: &Element, shape: Shape, boxed: Option<BoxStyle>, x: f32, y: f32, w: f32, h: f32) -> usize {
    let info = ElementInfo {
        x,
        y,
        w,
        h,
        shape,
        back: (el.mode == Mode::Opaque).then_some(el.backcolor),
        fore: el.forecolor,
        boxed,
        len: 0,
        alt: None,
        // A table is what its element says it is, whatever its content.
        tag: el.tag.or(matches!(el.kind, ElementKind::Table(_)).then_some(Tag::Table)),
    };
    let frame = matches!(info.shape, Shape::Frame);
    out.push(Laid { item: PrintItem::Element(Arc::new(info)), deferred: None });
    let mark = out.len() - 1;
    if let Some(table) = el.hints.as_ref().filter(|_| frame).and_then(|h| h.table_mark()) {
        out.push(Laid { item: table.item(x, y, w, h), deferred: None });
    }
    mark
}

/// Where an element's link leads, the anchor it is and its bookmark, evaluated now.
fn link_info(le: &mut LayoutEnv, link: &crate::model::Hyperlink, x: f32, y: f32, w: f32, h: f32) -> Result<Option<LinkInfo>> {
    use crate::model::LinkKind;
    let text = |e: &Option<Expr>| -> Result<Option<String>> {
        Ok(match e {
            Some(e) => match eval(e, le.scope, le.env)? {
                Value::Null => None,
                v => Some(v.to_java_string()).filter(|s| !s.is_empty()),
            },
            None => None,
        })
    };
    let reference = text(&link.reference)?;
    let anchor = text(&link.anchor)?;
    let page = text(&link.page)?.and_then(|p| p.trim().parse::<f64>().ok()).filter(|p| *p >= 1.0).map(|p| p as u32);
    let target = match link.kind {
        LinkKind::None => None,
        LinkKind::Reference => reference.map(LinkTarget::Url),
        LinkKind::LocalAnchor => anchor.map(LinkTarget::Anchor),
        LinkKind::LocalPage => page.map(LinkTarget::Page),
        LinkKind::RemoteAnchor => reference.zip(anchor).map(|(file, anchor)| LinkTarget::RemoteAnchor { file, anchor }),
        LinkKind::RemotePage => reference.zip(page).map(|(file, page)| LinkTarget::RemotePage { file, page }),
    };
    let tooltip = text(&link.tooltip)?;
    let anchor_name = text(&link.anchor_name)?;
    let bookmark = match &link.bookmark_level_expr {
        Some(e) => match eval(e, le.scope, le.env)? {
            Value::Null => link.bookmark_level,
            v => v.to_java_string().trim().parse::<f64>().map(|v| v.max(0.0) as u32).unwrap_or(link.bookmark_level),
        },
        None => link.bookmark_level,
    };
    // A bookmark without an anchor name is kept too: a report book's table of contents lists
    // it with its element's text (`BookmarkStack.addBookmarks`).
    if target.is_none() && anchor_name.is_none() && bookmark == 0 {
        return Ok(None);
    }
    Ok(Some(LinkInfo { x, y, w, h, target, tooltip, anchor: anchor_name, bookmark }))
}

fn close_mark(out: &mut [Laid], mark: usize) {
    let len = out.len() - mark - 1;
    if let PrintItem::Element(info) = &mut out[mark].item {
        Arc::make_mut(info).len = len;
    }
}

fn box_items(boxed: &BoxStyle, x: f32, y: f32, w: f32, h: f32, out: &mut Vec<Laid>) {
    let mut push = |pen: Pen, x1: f32, y1: f32, x2: f32, y2: f32| {
        if pen.width > 0.0 {
            out.push(Laid { item: PrintItem::Line { x1, y1, x2, y2, pen }, deferred: None });
        }
    };
    // Like JasperReports, each side extends by half the width of its neighbours so corners
    // are closed.
    let (t, l, b, r) = (boxed.top.width / 2.0, boxed.left.width / 2.0, boxed.bottom.width / 2.0, boxed.right.width / 2.0);
    push(boxed.top, x - l, y, x + w + r, y);
    push(boxed.left, x, y - t, x, y + h + b);
    push(boxed.bottom, x - l, y + h, x + w + r, y + h);
    push(boxed.right, x + w, y - t, x + w, y + h + b);
}

/// Evaluates an image expression and loads the image it designates.
fn load_image(le: &mut LayoutEnv, img: &ImageElement) -> Result<Option<Arc<ImageData>>> {
    let value = match &img.expr {
        Some(e) => eval(e, le.scope, le.env)?,
        None => return Ok(None),
    };
    let loaded = match &value {
        Value::Null => return Ok(None),
        Value::Str(location) => le.images.load_location(location),
        Value::Bytes(bytes) => le.images.load_bytes(bytes),
        other => Err(Error::eval(format!("image expression returned {}", other.type_name()))),
    };
    match (loaded, img.on_error) {
        (Ok(data), _) => Ok(Some(data)),
        (Err(e), OnErrorType::Error) => Err(e),
        (Err(_), _) => Ok(None),
    }
}

/// Positions an image inside its box the way JasperReports' PDF exporter does: natural size
/// is one point per pixel, alignment offsets are whole points.
/// The height (and for `RealSize` the width) of an image element sized from its picture, the
/// way `JRFillImage.fitImage` works it out in whole points: the picture at one point a pixel,
/// narrowed to the element's width; on a page with less `room`, it goes to the next page,
/// or, at the top of a page already, shrinks to the room.
fn real_image_size(
    real: RealImage,
    data: &ImageData,
    el: &Element,
    room: Option<f32>,
    first_on_page: bool,
) -> (f32, Option<f32>) {
    let (real_w, real_h) = (f64::from(data.width), f64::from(data.height));
    let width = el.width.trunc() as f64;
    let (mut h, mut w) = (real_h, real_w);
    if real_w > width {
        h = (width / real_w * real_h).trunc();
        w = width;
    }
    if let Some(room) = room.map(|r| r.trunc() as f64) {
        if h > room && first_on_page {
            h = room.max(0.0);
            w = (h / real_h * real_w).trunc();
        }
    }
    (h as f32, (real == RealImage::Size).then_some(w as f32))
}

fn place_image(img: &ImageElement, data: Arc<ImageData>, x: f32, y: f32, w: f32, h: f32) -> PrintItem {
    let p = img.boxed.padding;
    let (bx, by) = (x + p.left, y + p.top);
    let (bw, bh) = ((w - p.left - p.right).max(0.0), (h - p.top - p.bottom).max(0.0));
    let (iw, ih) = (data.width as f32, data.height as f32);
    let factor = |a: HAlign| match a {
        HAlign::Center => 0.5,
        HAlign::Right => 1.0,
        _ => 0.0,
    };
    let vfactor = match img.valign {
        VAlign::Middle => 0.5,
        VAlign::Bottom => 1.0,
        VAlign::Top => 0.0,
    };
    let hfactor = factor(img.halign);
    match img.scale {
        ScaleImage::FillFrame => PrintItem::Image { x: bx, y: by, w: bw, h: bh, clip: None, image: data },
        ScaleImage::RetainShape => {
            // An SVG keeps its exact proportions (its size in whole points is for Clip).
            let (iw, ih) = match &data.pixels {
                crate::image::Pixels::Svg(svg) => (svg.tree.size().width(), svg.tree.size().height()),
                _ => (iw, ih),
            };
            let ratio = (bw / iw).min(bh / ih);
            let (dw, dh) = (iw * ratio, ih * ratio);
            let ox = (hfactor * (bw - dw)).trunc();
            let oy = (vfactor * (bh - dh)).trunc();
            PrintItem::Image { x: bx + ox, y: by + oy, w: dw, h: dh, clip: None, image: data }
        }
        ScaleImage::Clip => {
            let ox = (hfactor * (bw - iw)).trunc();
            let oy = (vfactor * (bh - ih)).trunc();
            PrintItem::Image { x: bx + ox, y: by + oy, w: iw, h: ih, clip: Some([bx, by, bw, bh]), image: data }
        }
    }
}

/// Per-element layout result before vertical positioning.
struct Measured {
    visible: bool,
    new_h: f32,
    /// Not printed or empty (for isRemoveLineWhenBlank).
    blank: bool,
    text: Option<String>,
    /// The number behind the text and its pattern (for exporters).
    number: Option<f64>,
    pattern: Option<String>,
    children: Option<BandLayout>,
    image: Option<Arc<ImageData>>,
    /// Filled subreport content.
    content: Option<Arc<Vec<Segment>>>,
    /// The part of refilled content cut on this page: its values evaluated later, which wait
    /// for the content's last page (see [`Settle`]).
    waiting: Option<Waiting>,
    /// Refilled content printed to its end on this page, after parts on pages before.
    settles: Option<Settled>,
    /// Laid-out barcode symbol.
    symbol: Option<crate::barcode::Symbol>,
    /// An image sized from its picture (`RealSize`): its x offset and width.
    image_box: Option<(f32, f32)>,
    /// A crosstab: where it starts, and the room it gets on this page (`None`: all of it).
    crosstab: Option<(crate::crosstab::Rest, Option<f32>)>,
    /// An icon label: its settings and what measuring it gave, to place its fields again once
    /// its final height is known.
    icon_label: Option<(crate::iconlabel::Settings, crate::iconlabel::Prepared)>,
    /// A table or list printed in a frame of its own: its box, and the frame's width once the
    /// table's printed columns are known.
    component_box: Option<crate::table::ComponentBox>,
}

/// Whether a frame's children change when the frame is stretched taller than they need: some
/// follow its height or bottom, and none is filled from data of its own.
fn follows_frame_height(children: &[Element]) -> bool {
    fn fills(els: &[Element]) -> bool {
        els.iter().any(|e| match &e.kind {
            ElementKind::Subreport(_)
            | ElementKind::Table(_)
            | ElementKind::List(_)
            | ElementKind::Crosstab(_)
            | ElementKind::CrosstabRest(_)
            | ElementKind::Content { .. } => true,
            ElementKind::Frame { children, .. } => fills(children),
            _ => false,
        })
    }
    let follows = children.iter().any(|e| {
        let group_bottom = crate::model::element_group(e.key.as_deref()).1;
        matches!(e.stretch_type, StretchType::ContainerHeight | StretchType::RelativeToBandHeight)
            || (e.stretch_type == StretchType::ContainerBottom && !group_bottom)
            || e.position_type == PositionType::FixRelativeToBottom
    });
    follows && !fills(children)
}

/// Whether an element whose element group path is `member` is in the group `group` (the band or
/// frame itself when empty), directly or in a group inside it.
fn in_group(member: &str, group: &str) -> bool {
    member == group || (member.starts_with(group) && member.as_bytes().get(group.len()) == Some(&b'/'))
}

/// How much the element group `group` grew, as JasperReports measures it
/// (JRFillElementGroup.getStretchHeightDiff): from the element that now ends highest to the
/// lowest end, against the same span in the design (from the element designed to end highest);
/// what is not printed only counts in the design. For the band or frame itself the designed
/// span is taken in the elements' vertical order, as JRFillElementContainer.initElements does.
/// Where the container is cut at `avail`, what goes on past it ends there, as JasperReports
/// prepares an element that does not fit (it takes the room left and overflows).
#[allow(clippy::too_many_arguments)]
fn group_growth(
    group: &str,
    groups: &[(&str, bool)],
    elements: &[&Element],
    order: &[usize],
    ey: &[f32],
    new_y: &[f32],
    measured: &[Measured],
    avail: Option<f32>,
) -> f32 {
    let design_order: Vec<usize> = (0..elements.len()).collect();
    let members = |seq: &[usize]| -> Vec<usize> { seq.iter().copied().filter(|&j| in_group(groups[j].0, group)).collect() };
    let designed = members(if group.is_empty() { order } else { &design_order });
    let (mut top, mut bottom) = (None::<usize>, f32::MIN);
    for &j in &designed {
        let end = ey[j] + elements[j].height;
        if top.is_none_or(|t| end < ey[t] + elements[t].height) {
            top = Some(j);
        }
        bottom = bottom.max(end);
    }
    let (mut now_top, mut now_bottom) = (None::<usize>, f32::MIN);
    for j in members(&design_order) {
        if !measured[j].visible {
            continue;
        }
        let ends = |k: usize| {
            let end = new_y[k] + measured[k].new_h;
            avail.map_or(end, |a| end.min(a.max(new_y[k])))
        };
        let end = ends(j);
        if now_top.is_none_or(|t| end < ends(t)) {
            now_top = Some(j);
        }
        now_bottom = now_bottom.max(end);
    }
    match (top, now_top) {
        (Some(t), Some(n)) => ((now_bottom - new_y[n]) - (bottom - ey[t])).max(0.0),
        _ => 0.0,
    }
}

/// Whether `el` is a text field whose value is evaluated after its band is laid out.
fn evaluated_later(el: &Element) -> bool {
    matches!(&el.kind, ElementKind::Text(TextElement { content: TextContent::Expression { evaluation_time, .. }, .. })
        if !matches!(evaluation_time, EvaluationTime::Now | EvaluationTime::Band))
}

/// The style property expressions of `el` left for when its value is evaluated (see
/// [`evaluated_later`]), already for its conditional-style variant.
fn later_style(el: &Element) -> Option<&Expr> {
    el.conditional.as_ref().filter(|c| c.variants.is_empty()).and_then(|c| crate::model::style_properties(c).1)
}

/// The expression with an element's style property expressions ([`crate::model::STYLE_PROPERTIES`])
/// for conditional-style variant `variant` only (which is then variant 0).
fn one_variant(styled: &Expr, variant: usize) -> Expr {
    let mut out = styled.clone();
    if let Expr::Method { target, .. } = &mut out {
        if let Expr::Lit(Value::Json(info)) = target.as_ref() {
            let mut info = (**info).clone();
            info["layered"] = serde_json::Value::Array(vec![info["layered"][variant].clone()]);
            **target = Expr::Lit(Value::Json(Arc::new(info)));
        }
    }
    out
}

/// Evaluates the style and PDF field properties of an element ([`crate::model::STYLE_PROPERTIES`]).
/// A null or failed style expression keeps the underlying style. Field expressions override
/// their fixed properties, including null, and evaluation failures propagate like text failures.
/// Returns the print condition when it was checked for field properties, to reuse during layout.
fn apply_style_properties(
    el: &mut Element,
    styled: &Expr,
    variant: usize,
    part: StyledPart,
    scope: &dyn Scope,
    env: &EvalEnv,
    fonts: &mut FontSet,
) -> Result<Option<bool>> {
    let Expr::Method { target, args, .. } = styled else { return Ok(None) };
    let Expr::Lit(Value::Json(info)) = target.as_ref() else { return Ok(None) };
    let field_properties = info.get("pdf_field").filter(|_| part == StyledPart::Text).and_then(|v| v.as_object());
    // Deferred elements have already passed printWhen when their band was laid out.
    let field_visible = field_properties.is_some()
        && (evaluated_later(el)
            || match &el.print_when {
                Some(e) => condition(&eval(e, scope, env)?, env)?,
                None => true,
            });
    let mut values = Vec::new();
    let mut field_values = Vec::new();
    for pair in args.chunks(2) {
        if let [Expr::Lit(name), e] = pair {
            let name = name.to_java_string();
            if let Some(name) = name.strip_prefix(crate::jrxml::PDF_FIELD_PREFIX) {
                if field_visible {
                    let value = eval(e, scope, env)?;
                    field_values.push((name.to_string(), (!matches!(value, Value::Null)).then(|| value.to_java_string())));
                }
            } else {
                match eval(e, scope, env) {
                    Ok(Value::Null) | Err(_) => {}
                    Ok(v) => values.push((name, v.to_java_string())),
                }
            }
        }
    }
    // A text whose properties all have no value still takes its template's paragraph settings
    // again, over those the values of an earlier row set.
    if !values.is_empty() || matches!(el.kind, ElementKind::Text(_)) {
        crate::jrxml::apply_style_properties(el, info, variant, &values, fonts);
    }
    if let (Some(properties), ElementKind::Text(te)) = (field_properties.filter(|_| field_visible), &mut el.kind) {
        te.field = crate::jrxml::form_field(|name| {
            if let Some((_, value)) = field_values.iter().find(|(n, _)| n == name) {
                // A present null value suppresses the PDF writer's fallback to the text.
                if name == "value" {
                    Some(value.clone().unwrap_or_default())
                } else {
                    value.clone()
                }
            } else {
                properties.get(name).and_then(|v| v.as_str()).map(str::to_string)
            }
        });
    }
    Ok(field_properties.map(|_| field_visible))
}

/// Moves down what floats below element `i` after it stretched, and what floats below those
/// (JRFillElement.moveDependantElements): each keeps its designed distance to the bottom of the
/// element above it, less what blank elements between them gave back.
fn push_down(i: usize, elements: &[&Element], ey: &[f32], new_y: &mut [f32], measured: &[Measured], collapsed_above: &[f32]) {
    let mut pending = vec![i];
    while let Some(i) = pending.pop() {
        let above = elements[i];
        for (j, el) in elements.iter().enumerate() {
            let overlaps = above.x < el.x + el.width && el.x < above.x + above.width;
            if j == i || el.position_type != PositionType::Float || !overlaps || ey[i] + above.height > ey[j] + 1e-3 {
                continue;
            }
            let y = new_y[i] + measured[i].new_h + (ey[j] - (ey[i] + above.height)) - (collapsed_above[j] - collapsed_above[i]);
            if y > new_y[j] + 1e-3 {
                new_y[j] = y;
                if measured[j].visible {
                    pending.push(j);
                }
            }
        }
    }
}

/// Lays out `elements` in a container of design height `design_h`. With `avail`, content
/// below that height is not printed but returned as [`BandLayout::rest`], the way
/// JasperReports splits a stretching band or frame across pages.
fn layout_elements(le: &mut LayoutEnv, original: &[Element], design_h: f32, avail: Option<f32>) -> Result<BandLayout> {
    let (original, _) = frame_children(original);
    let min_height = std::mem::take(&mut le.min_height);
    // 0. Pick each element's conditional-style variant.
    let mut resolved: Vec<(std::borrow::Cow<Element>, Option<bool>)> = Vec::with_capacity(original.len());
    for el in original {
        let mut visible = None;
        let element = match &el.conditional {
            // A continuation already has its variant, with properties awaiting evaluation.
            Some(_) if later_style(el).is_some() => std::borrow::Cow::Borrowed(el),
            Some(c) => {
                let (conditions, styled) = crate::model::style_properties(c);
                let mut mask = 0;
                for (i, cond) in conditions.iter().enumerate() {
                    if condition(&eval(cond, le.scope, le.env)?, le.env)? {
                        mask |= 1 << i;
                    }
                }
                let v = &c.variants[mask];
                let mut e = el.clone();
                e.conditional = None;
                e.mode = v.mode;
                e.forecolor = v.forecolor;
                e.backcolor = v.backcolor;
                e.kind = v.kind.clone();
                FontSet::pick_paragraph(&mut e, mask);
                // Style properties: evaluated now, or with the value of a text field evaluated
                // later (PropertyStyleProvider: an element whose evaluation time is not Now).
                if let Some(styled) = styled {
                    if evaluated_later(&e) {
                        let later = one_variant(styled, mask);
                        e.conditional = Some(Box::new(ConditionalStyles { conditions: vec![later], variants: Vec::new() }));
                    } else if let ElementKind::Frame { .. } = e.kind {
                        // JasperReports keeps the first look of a frame for each style it
                        // takes (JRFillFrame.getTemplate caches it by style, whatever its style
                        // properties give later), in 6.20.6 and 7.1.1 alike.
                        let key = format!("{mask}{styled:?}");
                        match le.frame_styles.get(&key) {
                            Some(look) => {
                                (e.mode, e.forecolor, e.backcolor) = (look.mode, look.forecolor, look.backcolor);
                                e.kind = look.kind.clone();
                            }
                            None => {
                                apply_style_properties(&mut e, styled, mask, StyledPart::Text, le.scope, le.env, le.fonts)?;
                                let look = StyledParts {
                                    mode: e.mode,
                                    forecolor: e.forecolor,
                                    backcolor: e.backcolor,
                                    kind: e.kind.clone(),
                                };
                                le.frame_styles.insert(key, look);
                            }
                        }
                    } else {
                        visible = apply_style_properties(&mut e, styled, mask, StyledPart::Text, le.scope, le.env, le.fonts)?;
                    }
                }
                std::borrow::Cow::Owned(e)
            }
            None => std::borrow::Cow::Borrowed(el),
        };
        resolved.push((element, visible));
    }
    // 0b. A table or list printed in a frame of its own (model::COMPONENT_BOX) is laid out as
    // the component, its box kept aside.
    let mut boxes: Vec<Option<crate::table::ComponentBox>> = Vec::with_capacity(resolved.len());
    for (r, _) in resolved.iter_mut() {
        let unwrapped = crate::table::unwrap(&r.kind).map(|(kind, b)| (crate::table::with_kind(r, kind.clone()), b));
        boxes.push(unwrapped.as_ref().map(|(_, b)| *b));
        if let Some((el, _)) = unwrapped {
            *r = std::borrow::Cow::Owned(el);
        }
    }
    let elements: Vec<&Element> = resolved.iter().map(|(c, _)| c.as_ref()).collect();
    let breaks = le.breaks;
    let at_top = breaks.on && (breaks.page_top || breaks.column_top);
    // What an element that may hold breaks of its own (a frame, a subreport) needs to know.
    let mut inside: Vec<Breaks> = vec![Breaks { nested: true, ..breaks }; elements.len()];
    let mut printed_values = Vec::new();
    let mut returns = Vec::new();
    let mut ignored_break = false;
    let mut needs: f32 = 0.0;

    // 1. Evaluate and measure every element at its own size.
    let mut measured = Vec::with_capacity(elements.len());
    for (idx, el) in elements.iter().enumerate() {
        let visible = match resolved[idx].1 {
            Some(visible) => visible,
            None => match &el.print_when {
                Some(e) => condition(&eval(e, le.scope, le.env)?, le.env)?,
                None => true,
            },
        };
        let mut m = Measured {
            visible,
            blank: !visible,
            new_h: el.height,
            text: None,
            number: None,
            pattern: None,
            children: None,
            image: None,
            content: None,
            waiting: None,
            settles: None,
            symbol: None,
            crosstab: None,
            image_box: None,
            icon_label: None,
            component_box: boxes[idx],
        };
        if visible && at_top && !breaks.nested && matches!(el.kind, ElementKind::Frame { .. } | ElementKind::Subreport(_)) {
            inside[idx].above = prints_above(idx, &elements, &resolved, le)?;
        }
        le.breaks = inside[idx];
        if visible {
            match &el.kind {
                ElementKind::Text(te) => {
                    let deferred = matches!(&te.content, TextContent::Expression { evaluation_time, .. }
                        if !matches!(evaluation_time, EvaluationTime::Now | EvaluationTime::Band));
                    le.fonts.enter_paragraph(el);
                    if !deferred {
                        let tv = text_value_full(&te.content, le.scope, le.env)?;
                        m.number = tv.number;
                        m.pattern = tv.pattern;
                        let text = tv.text;
                        if te.stretch && !no_characters(te, el.forecolor, &text) {
                            // A text that is one line break is one empty line in JasperReports'
                            // TextMeasurer (its first and last paragraph are the same), not two:
                            // its markup's too (HTML's `<p></p>` or `<br/><br/>`).
                            let lone_break = match te.markup {
                                crate::rich::Markup::None => text.replace("\r\n", "\n") == "\n",
                                markup => crate::rich::parse(&text, &run_style(te, el.forecolor), markup).text == "\n",
                            };
                            let measured = if lone_break { "" } else { text.as_str() };
                            let (_, mut needed) =
                                text_item(le.fonts, te, el.forecolor, 0.0, 0.0, el.width, el.height, measured, false);
                            // In a band that does not grow, only the lines that fit above its
                            // bottom (JRFillTextField.canOverflow).
                            if let Some(a) = avail.filter(|a| le.fixed && el.y + needed > a + 1e-3) {
                                needed = fitted_height(le.fonts, te, el.forecolor, el.width, measured, a - el.y);
                            }
                            // JasperReports 6 keeps element geometry in whole points.
                            m.new_h = el.height.max((needed - 1e-3).ceil());
                        }
                        m.blank = text.is_empty();
                        m.text = Some(text);
                    }
                }
                ElementKind::Image(img) => {
                    m.image = load_image(le, img)?;
                    m.blank = m.image.is_none();
                    if let (Some(real), Some(data)) = (img.real, &m.image) {
                        let room = avail.map(|a| a - el.y - img.boxed.padding.top - img.boxed.padding.bottom);
                        let (h, w) = real_image_size(real, data, el, room, le.first_on_page);
                        m.new_h = h + img.boxed.padding.top + img.boxed.padding.bottom;
                        if let Some(w) = w.filter(|w| *w != el.width) {
                            let dx = match img.halign {
                                HAlign::Right => el.width - w,
                                HAlign::Center => (0.5 * (el.width - w)).trunc(),
                                _ => 0.0,
                            };
                            m.image_box = Some((dx, w));
                        }
                    }
                }
                ElementKind::Frame { children, boxed } if crate::iconlabel::of(children).is_some() => {
                    let Some((settings, label, icon)) = crate::iconlabel::of(children) else { unreachable!() };
                    // It takes the room it asks for in the band, never less than designed, but
                    // is printed as tall as it asks to be (see step 4), its fields placed for
                    // that height.
                    let prepared = prepare_icon_label(le, el, boxed, label, icon)?;
                    m.new_h = el.height.max(prepared.height);
                    let fields = icon_label_children(settings, &prepared, boxed, label, icon, el.width, prepared.height);
                    let inner = layout_elements(le, &fields, prepared.height, None)?;
                    printed_values.extend(inner.printed_values.iter().cloned());
                    returns.extend(inner.returns.iter().cloned());
                    m.children = Some(inner);
                    m.icon_label = Some((settings, prepared));
                }
                ElementKind::Frame { children, boxed } => {
                    // The children are laid out inside the frame's top and bottom padding, and
                    // the frame is as tall as they need plus that padding (JRFillFrame).
                    let (top, bottom) = (boxed.padding.top, boxed.padding.bottom);
                    let inner = layout_elements(le, children, (el.height - top - bottom).max(0.0), None)?;
                    // Moving the content up reduces the space the frame needs, down to
                    // its declared height. The children still stretch by the same amount.
                    let shift = frame_children(children).1;
                    m.new_h = el.height.max(inner.height - shift + top + bottom);
                    printed_values.extend(inner.printed_values.iter().cloned());
                    returns.extend(inner.returns.iter().cloned());
                    m.children = Some(inner);
                }
                ElementKind::Subreport(sr) => {
                    let (segments, values, broken) = run_subreport(le, sr)?;
                    ignored_break |= broken;
                    returns.extend(values);
                    m.new_h = el.height.max(Segment::flow_height(&segments));
                    m.blank = segments.is_empty();
                    m.content = Some(segments);
                }
                ElementKind::List(l) => {
                    let report = crate::table::list_report(l, el.width);
                    let (segments, _) = run_dataset_report(le, &l.run, report, "list", false)?;
                    m.new_h = el.height.max(Segment::flow_height(&segments));
                    m.blank = segments.is_empty();
                    m.content = Some(segments);
                }
                ElementKind::Table(t) => {
                    let (segments, columns_width, broken) = run_table(le, t, el.width)?;
                    ignored_break |= broken;
                    let padding = m.component_box.map_or(0.0, |b| b.vertical_padding());
                    if let Some(b) = &mut m.component_box {
                        b.width = b.width.max(columns_width + b.boxed.padding.left + b.boxed.padding.right);
                    }
                    m.new_h = el.height.max(Segment::flow_height(&segments) + padding);
                    m.blank = segments.is_empty();
                    m.content = Some(segments);
                }
                ElementKind::Barcode(bc) => {
                    m.symbol = barcode_symbol(bc, el, le)?;
                    m.blank = m.symbol.is_none();
                }
                ElementKind::Content { segments, .. } => {
                    let segments = last_rest(le, segments)?;
                    let padding = m.component_box.map_or(0.0, |b| b.vertical_padding());
                    m.new_h = el.height.max(rest_of(le.images, &segments).height() + padding);
                    m.content = Some(segments);
                }
                ElementKind::Crosstab(ct) => {
                    let filled = fill_crosstab(le, ct, el)?;
                    let rest = crate::crosstab::Rest { filled, part: 0, row: 0 };
                    m.new_h = el.height.max(rest.filled.plan(0, 0, f32::INFINITY).1);
                    m.blank = rest.filled.rows.is_empty();
                    m.crosstab = Some((rest, None));
                }
                ElementKind::CrosstabRest(rest) => {
                    m.new_h = rest.filled.plan(rest.part, rest.row, f32::INFINITY).1;
                    m.crosstab = Some((rest.clone(), None));
                }
                _ => {}
            }
            // isPrintRepeatedValues="false": skip when the value is the one printed last time.
            if !el.print_repeated_values {
                let key = &original[idx] as *const Element as usize;
                let value = m.text.clone().unwrap_or_default();
                let reprint = (el.print_in_first_whole_band && le.first_on_page)
                    || el.print_when_group_changes.as_ref().is_some_and(|g| le.changed_groups.contains(g));
                // A static text always says the same, so it counts as repeated from the start:
                // it only prints where a repeated value is printed again. (With
                // isPrintWhenDetailOverflows that makes the "(continued)" label of a band
                // that goes on to the next page.)
                let fixed = matches!(&el.kind, ElementKind::Text(te) if matches!(te.content, TextContent::Static(_)));
                if !reprint && (fixed || le.repeated.get(&key) == Some(&value)) {
                    m.visible = false;
                    m.blank = true;
                } else {
                    printed_values.push((key, value));
                }
            }
        }
        let inside = match &m.children {
            Some(inner) => inner.needs,
            None => m.content.as_ref().map_or(0.0, |c| page_needs(le.images, c)),
        };
        if m.visible && inside > 0.0 {
            needs = needs.max(el.y + inside);
            if avail.is_some_and(|a| el.y + inside > a + 1e-3) {
                // It goes on on the next page although it is not that tall.
                m.new_h = BROKEN_HEIGHT;
            }
        }
        measured.push(m);
    }
    le.breaks = breaks;
    let broken_inside =
        |m: &Measured| m.visible && (m.new_h >= BROKEN_HEIGHT || m.children.as_ref().is_some_and(|c| c.has_break));
    if breaks.on && avail.is_none() && measured.iter().any(broken_inside) {
        return Ok(BandLayout { height: f32::INFINITY, has_break: true, measured: true, ..Default::default() });
    }

    // 1b. isRemoveLineWhenBlank: blank elements print nothing; whether their space goes too is
    // decided once the others have stretched and moved (2b).
    let ey: Vec<f32> = elements.iter().map(|e| e.y).collect();
    let mut design_h = design_h;
    let mut removable: Vec<usize> = Vec::new();
    for (i, el) in elements.iter().enumerate() {
        if el.remove_line_when_blank && measured[i].blank {
            removable.push(i);
            measured[i].visible = false;
        }
    }

    // 2. Float elements down by the growth of the elements above them.
    let mut new_y: Vec<f32> = ey.clone();
    let mut order: Vec<usize> = (0..elements.len()).collect();
    order.sort_by(|&a, &b| ey[a].partial_cmp(&ey[b]).unwrap_or(std::cmp::Ordering::Equal));
    // The breaks that apply push down all that is under them, floating or not; what they push
    // past the cut stays there.
    let mut breaking = vec![false; elements.len()];
    let mut pushed_out = vec![false; elements.len()];
    let mut page_break = false;
    // Whether something of the band is printed above the element at hand.
    let mut printed = breaks.nested && breaks.above;
    for (pos, &i) in order.iter().enumerate() {
        let el = &elements[i];
        let mut shift: f32 = 0.0;
        for &j in &order[..pos] {
            let above = &elements[j];
            let overlaps = match breaking[j] {
                true => el.position_type != PositionType::FixRelativeToBottom,
                false => el.position_type == PositionType::Float && above.x < el.x + el.width && el.x < above.x + above.width,
            };
            if ey[j] + above.height <= ey[i] + 1e-3 && overlaps && measured[j].visible {
                let growth = new_y[j] + measured[j].new_h - (ey[j] + above.height);
                shift = shift.max(growth);
                pushed_out[i] |= breaking[j] || pushed_out[j];
            }
        }
        new_y[i] = ey[i] + shift.max(0.0);
        if !breaks.on || !measured[i].visible {
            continue;
        }
        let top = match el.kind {
            ElementKind::Break => breaks.page_top,
            ElementKind::ColumnBreak => breaks.column_top,
            _ => {
                printed |= !breaks.nested && avail.is_none_or(|a| new_y[i] + el.height <= a + 1e-3);
                continue;
            }
        };
        if (!top || printed) && avail.is_none_or(|a| new_y[i] + el.height <= a + 1e-3) {
            let Some(a) = avail else {
                return Ok(BandLayout { height: f32::INFINITY, has_break: true, measured: true, ..Default::default() });
            };
            measured[i].new_h = a - new_y[i];
            breaking[i] = true;
            page_break |= matches!(el.kind, ElementKind::Break);
        }
        printed |= !breaks.nested && avail.is_none_or(|a| new_y[i] + el.height <= a + 1e-3);
    }
    let has_break = breaking.contains(&true);

    // 2b. Each blank element's range collapses when nothing else printed overlaps it where it
    // is now, after the elements above it have stretched and floated: what is below moves up,
    // and what is above keeps that much less space to the container's bottom. This is
    // JasperReports' JRFillElementContainer.removeBlankElements, run in the elements' order;
    // without stretching it comes to the ranges of the design.
    let mut collapsed_below = vec![0.0f32; elements.len()];
    let mut collapsed_above = vec![0.0f32; elements.len()];
    let mut removed = 0.0f32;
    for &i in &removable {
        let gap = elements[i].height;
        let (top, bottom) = (new_y[i], new_y[i] + gap);
        if gap <= 0.0 || top < -1e-3 {
            continue;
        }
        let printed = |j: usize| measured[j].visible && !measured[j].blank;
        let container_bottom = if (0..elements.len()).any(|j| measured[j].visible) {
            (0..elements.len())
                .filter(|&j| measured[j].visible)
                .map(|j| new_y[j] + measured[j].new_h + (design_h - (ey[j] + elements[j].height) - collapsed_below[j]).max(0.0))
                .fold(0.0f32, f32::max)
        } else {
            design_h - removed
        };
        if bottom > container_bottom + 1e-3 {
            continue;
        }
        let occupied = (0..elements.len())
            .any(|j| j != i && printed(j) && new_y[j] < bottom - 1e-3 && new_y[j] + measured[j].new_h > top + 1e-3);
        if occupied {
            continue;
        }
        for j in 0..elements.len() {
            if new_y[j] + measured[j].new_h <= top + 1e-3 && j != i {
                collapsed_below[j] += gap;
            }
            if new_y[j] >= bottom - 1e-3 {
                new_y[j] -= gap;
                collapsed_above[j] += gap;
            }
        }
        removed += gap;
    }

    // 2c. What stretches with its element group (RelativeToTallestObject, ElementGroupHeight,
    // ElementGroupBottom) grows by what that group grew, before the container's height is
    // known, and pushes down what floats below it (JRFillElementContainer
    // .stretchElementsToElementGroup). The group is the innermost <elementGroup> around the
    // element, or its band or frame.
    let natural: Vec<f32> = measured.iter().map(|m| m.new_h).collect();
    let groups: Vec<(&str, bool)> = elements
        .iter()
        .map(|e| {
            let (path, bottom, _) = crate::model::element_group(e.key.as_deref());
            (path, bottom)
        })
        .collect();
    let mut grown: Vec<(&str, f32)> = Vec::new();
    for &i in &order {
        let el = elements[i];
        let (path, bottom) = groups[i];
        let with_group = match el.stretch_type {
            StretchType::RelativeToTallestObject => true,
            StretchType::ContainerBottom => bottom,
            _ => false,
        };
        if !with_group || !measured[i].visible {
            continue;
        }
        let growth = match grown.iter().find(|g| g.0 == path) {
            Some(g) => g.1,
            None => {
                let g = group_growth(path, &groups, elements.as_slice(), &order, &ey, &new_y, &measured, avail);
                grown.push((path, g));
                g
            }
        };
        let target = if bottom { ey[i] + el.height + growth - new_y[i] } else { el.height + growth };
        if target > measured[i].new_h + 1e-3 {
            measured[i].new_h = target;
            push_down(i, elements.as_slice(), &ey, &mut new_y, &measured, &collapsed_above);
        }
    }

    // 3. Container height.
    // Each element keeps the distance from its bottom to the band's bottom, as in
    // JasperReports: what stretches pushes the bottom down by its own growth, whatever else
    // sits lower in the band.
    let kept = (0..elements.len())
        .filter(|&i| measured[i].visible)
        .map(|i| new_y[i] + measured[i].new_h + (design_h - (ey[i] + elements[i].height) - collapsed_below[i]).max(0.0))
        .fold(0.0f32, f32::max);
    // The design's height, less what blank elements took away.
    design_h = (design_h - removed).max(0.0);
    let full = design_h.max(kept).max(min_height);
    // A band that does not grow is at most as tall as its room, which is what its elements
    // stretch with (JRFillElementContainer.prepareStretchHeight).
    let height = match avail {
        Some(a) if le.fixed => full.min(a.max(design_h)),
        _ => full,
    };
    let growth = height - design_h;
    // 4. Emit primitives, cutting at `avail` when the content does not fit.
    let limit = match avail {
        Some(a) if full > a + 1e-3 => Some(a),
        _ => None,
    };
    // What elements stretch by with their container: where it is cut, only down to the cut, less
    // the space they were designed with below them (JRFillElementContainer.prepareStretchHeight).
    let stretch = limit.map_or(growth, |a| (a - design_h).min(growth));
    // What JasperReports stretches ContainerBottom elements by: the container's height less
    // its designed height, blank elements' space included.
    let container_stretch = stretch - removed;
    let mut out = BandLayout {
        height: limit.unwrap_or(height),
        printed_values,
        returns,
        measured: le.measure,
        has_break,
        page_break,
        ignored_break,
        needs,
        ..Default::default()
    };
    let mut rest: Vec<Element> = Vec::new();
    let mut reprint: Vec<Element> = Vec::new();
    // What an element leaves for the next page keeps its frame (a table or list with a box).
    let mut boxed_from = (0, 0);
    // How much of the rest and of what is printed again each element left (see 4b).
    let mut left: Vec<(usize, usize)> = Vec::with_capacity(elements.len() + 1);
    for (i, el) in elements.iter().enumerate() {
        left.push((rest.len(), reprint.len()));
        if i > 0 {
            rebox(&mut rest[boxed_from.0..], &mut reprint[boxed_from.1..], boxes[i - 1], &measured[i - 1]);
        }
        boxed_from = (rest.len(), reprint.len());
        let m = &mut measured[i];
        if !m.visible {
            // A blank element that removes its line still does where the band continues.
            if el.remove_line_when_blank && m.blank && limit.is_some_and(|a| new_y[i] >= a - 1e-3) {
                let mut blank = freeze(el, None);
                blank.print_when = Some(Expr::Lit(Value::Bool(false)));
                rest.push(blank);
            }
            continue;
        }
        let mut h = m.new_h;
        let mut y = new_y[i];
        match el.stretch_type {
            StretchType::RelativeToBandHeight | StretchType::ContainerHeight => h = h.max(el.height + stretch),
            // Keeps the distance from its bottom to the container's bottom it was designed with
            // (JRFillElement.stretchElementToContainer); ElementGroupBottom did so in 2c.
            StretchType::ContainerBottom if !groups[i].1 => {
                let top = if el.position_type == PositionType::FixRelativeToBottom { y + growth } else { y };
                h = h.max(el.y + el.height + container_stretch - top);
            }
            // Stretched with its element group in 2c.
            StretchType::RelativeToTallestObject | StretchType::ContainerBottom | StretchType::NoStretch => {}
        }
        // An icon label that does not stretch with its container is printed as tall as it
        // asked to be, even when that is less than its designed height: JasperReports gives
        // the component the height it prepared (JRFillComponentElement.setStretchHeight), not
        // the element's, unless the container stretches it further.
        if let (Some((_, p)), StretchType::NoStretch) = (&m.icon_label, el.stretch_type) {
            h = p.height;
        }
        if el.position_type == PositionType::FixRelativeToBottom {
            y += growth;
        }
        let (x, w) = (el.x, el.width);
        let mut frame_split: Option<(BandLayout, BoxStyle)> = None;
        le.breaks = inside[i];
        out.asks_again |= asks_again(el);
        if let Some(a) = limit {
            // What stays at the band's bottom waits for the page the band ends on.
            let waits = has_break && el.position_type == PositionType::FixRelativeToBottom;
            if y >= a - 1e-3 || pushed_out[i] || waits {
                // Entirely below the cut: continues on the next page.
                rest.push(freeze(el, m.text.take()));
                continue;
            }
            // Whether the element continues on the next page (a frame's children that did not
            // fit, the rest of a text): it is not printed again in full there.
            let continued = rest.len();
            if y + h > a + 1e-3 {
                match &el.kind {
                    // A text whose own height does not fit moves whole to the next page, as in
                    // JasperReports; only one that fits and then stretches past the cut splits.
                    ElementKind::Text(_) if y + el.height > a + 1e-3 => {
                        rest.push(freeze(el, m.text.take()));
                        continue;
                    }
                    ElementKind::Text(te) if te.stretch && m.text.is_some() => {
                        le.fonts.enter_paragraph(el);
                        let text = m.text.take().unwrap_or_default();
                        let p = te.boxed.padding;
                        let (cw, room) = ((w - p.left - p.right).max(0.0), a - y - p.top - p.bottom);
                        // How many lines stay on this page, and what continues on the next.
                        let (k, cont) = match text_form(le.fonts, te, el.forecolor, &text) {
                            TextForm::Styled(st) if te.markup != crate::rich::Markup::None => {
                                // Styled text continues on the next page as styled markup.
                                let base = run_style(te, el.forecolor);
                                let (k, total, rest_at) = crate::rich::lines_that_fit_in(&st, le.fonts, te, w, room);
                                let raw = crate::rich::parse(&text, &base, te.markup);
                                let styled = |s: String| {
                                    let mut e = freeze(el, Some(s));
                                    if let ElementKind::Text(t) = &mut e.kind {
                                        t.markup = crate::rich::Markup::Styled;
                                    }
                                    e
                                };
                                let cont = match k {
                                    0 => Some(styled(raw.to_styled_markup(&base))),
                                    k if k < total => Some(styled(raw.tail(rest_at).to_styled_markup(&base))),
                                    _ => None,
                                };
                                (k, cont)
                            }
                            TextForm::Styled(st) => {
                                // Plain text in more than one font continues as plain text.
                                let (k, total, rest_at) = crate::rich::lines_that_fit_in(&st, le.fonts, te, w, room);
                                let cont = match k {
                                    0 => Some(freeze(el, Some(text.clone()))),
                                    k if k < total => Some(freeze(el, Some(st.text[rest_at..].to_string()))),
                                    _ => None,
                                };
                                (k, cont)
                            }
                            TextForm::Plain(te) => {
                                let hyphenator = le.fonts.hyphenator();
                                let before = le.fonts.spacing_before(&te);
                                let face = le.fonts.resolve(&te.style.font);
                                let f = le.fonts.face(face);
                                let lines = break_lines_hyphenated(&text, f, te.style.font.size, cw, Measure::Fill, hyphenator);
                                let vm = vertical_metrics(f, te.style.font.size, te.style.line_spacing);
                                let k = vm.lines_that_fit(room - before);
                                let cont = match k {
                                    0 => Some(freeze(el, Some(text.clone()))),
                                    k if k < lines.len() => Some(freeze(el, Some(text_after_lines(&text, &lines, k)))),
                                    _ => None,
                                };
                                (k, cont)
                            }
                        };
                        rest.extend(cont);
                        if k == 0 {
                            continue;
                        }
                        // In a band that does not grow, the text is as tall as the lines it
                        // keeps; elsewhere it takes the page's room down to the cut.
                        h = if le.fixed {
                            let kept = fitted_height(le.fonts, te, el.forecolor, w, &text, a - y);
                            el.height.max(((kept - 1e-3).ceil()).min(a - y))
                        } else {
                            a - y
                        };
                        m.text = Some(text);
                    }
                    // An icon label is not split: one whose designed height does not fit moves
                    // whole to the next page (JRFillComponentElement.prepare); the rest ends at
                    // the cut.
                    ElementKind::Frame { children, .. } if crate::iconlabel::of(children).is_some() => {
                        if y + el.height > a + 1e-3 {
                            rest.push(freeze(el, None));
                            continue;
                        }
                        h = a - y;
                    }
                    // A frame whose designed height does not fit above the cut moves whole to
                    // the next page, as JasperReports does (JRFillFrame.prepare leaves it out of
                    // the page, and JRFillElementContainer.fillElements whatever is lower than
                    // the page's end); only one that fits and then stretches past the cut
                    // splits. On a page with nothing else on it, it splits all the same.
                    ElementKind::Frame { .. } if !le.split_tall && y + el.height > a + 1e-3 => {
                        rest.push(freeze(el, None));
                        continue;
                    }
                    ElementKind::Frame { children, boxed } => {
                        // The room for the children leaves out the frame's top and bottom
                        // padding, on every page the frame is printed on.
                        let (top, bottom) = (boxed.padding.top, boxed.padding.bottom);
                        let design = (el.height - top - bottom).max(0.0);
                        let inner = layout_elements(le, children, design, Some(a - y - top - bottom))?;
                        // Split because no page has more room, yet nothing in it fits: the next
                        // page would be the same.
                        let at_top = |rest: &Vec<Element>| rest.iter().any(|e| !is_placeholder(e) && e.y <= 1e-3);
                        if le.split_tall && !inner.has_break && inner.stuck() && inner.rest.as_ref().is_some_and(at_top) {
                            rest.push(freeze(el, None));
                            continue;
                        }
                        h = a - y;
                        // A frame split on a page with nothing else on it (one taller than the
                        // page) ends there once its children are all printed: the empty rest of
                        // its declared height would not fit the next page either.
                        let pending = inner.rest.clone().filter(|p| !(le.split_tall && p.is_empty()));
                        let ends = pending.is_none() && inner.rest.is_some();
                        // By default the break has no borders. DrawBorders keeps both configured pens.
                        let draw_borders = element_group(el.key.as_deref()).2.is_some_and(|k| k.starts_with(DRAW_BORDERS));
                        if let Some(mut pending) = pending {
                            let moved = move_to_top(&mut pending);
                            let (original, previous) = frame_children(children);
                            let shift = previous + moved;
                            // Only content continuing from fixed top positions has a common
                            // offset. Reprints and children following the frame can set their
                            // own origin at each break.
                            if shift > 0.0 && !pending.is_empty() && original.iter().all(fixed_frame_content) {
                                let mut marker = placeholder(el);
                                marker.key = None;
                                marker.kind = ElementKind::Unsupported(FRAME_SHIFT.to_string());
                                marker.height = shift;
                                pending.push(marker);
                            }
                            let mut cont: Element = (*el).clone();
                            cont.print_when = None;
                            let mut cont_box = *boxed;
                            if !draw_borders {
                                cont_box.top.width = 0.0;
                            }
                            cont.kind = ElementKind::Frame { children: pending, boxed: cont_box };
                            rest.push(cont);
                        }
                        let mut part_box = *boxed;
                        if !ends && !draw_borders {
                            part_box.bottom.width = 0.0;
                        }
                        frame_split = Some((inner, part_box));
                    }
                    ElementKind::Crosstab(_) | ElementKind::CrosstabRest(_) => {
                        // A crosstab breaks between its rows; the column headers print again
                        // where it continues.
                        let Some((rest_at, _)) = m.crosstab.take() else { continue };
                        let room = a - y;
                        let (chunks, _, next) = rest_at.filled.plan(rest_at.part, rest_at.row, room);
                        if chunks.is_empty() {
                            let mut cont = freeze(el, None);
                            cont.kind = ElementKind::CrosstabRest(rest_at);
                            rest.push(cont);
                            continue;
                        }
                        if let Some((part, row)) = next {
                            let mut cont = freeze(el, None);
                            cont.kind =
                                ElementKind::CrosstabRest(crate::crosstab::Rest { filled: rest_at.filled.clone(), part, row });
                            rest.push(cont);
                        }
                        m.crosstab = Some((rest_at, Some(room)));
                        h = a - y;
                    }
                    ElementKind::Subreport(_) | ElementKind::Table(_) | ElementKind::List(_) | ElementKind::Content { .. } => {
                        let framed = is_framed(&el.kind);
                        // Subreport content breaks between its bands; the page and column
                        // headers of the subreport are printed again where it continues.
                        let all = m.content.take().unwrap_or_default();
                        // One whose own height does not fit moves whole to the next page, even
                        // when its first rows would (JRFillSubreport and JRFillComponentElement
                        // prepare); one already going on from a page before splits anywhere.
                        if !le.split_tall && !matches!(el.kind, ElementKind::Content { .. }) && y + el.height > a + 1e-3 {
                            let mut cont = freeze(el, None);
                            cont.kind = ElementKind::Content { segments: all, framed };
                            rest.push(cont);
                            continue;
                        }
                        // A table's frame takes its top and bottom padding on every page.
                        let room = a - y - m.component_box.map_or(0.0, |b| b.vertical_padding());
                        let (all, k, refilled) = settle_cut(le, all, room)?;
                        let content = rest_of(le.images, &all);
                        // The content's bands that fit, and the next one with the page footer
                        // for a page that ends before it (see `ContentRest::bands`).
                        let mut bands = content.bands();
                        let segments: Vec<&Segment> = bands.by_ref().take(k).map(|(s, _)| s).collect();
                        let next = bands.next();
                        let only_headers = segments.iter().all(|s| s.header);
                        if k == 0 || (only_headers && next.is_some()) {
                            let mut cont = freeze(el, None);
                            cont.kind = ElementKind::Content { segments: all.clone(), framed };
                            rest.push(cont);
                            continue;
                        }
                        let mut part: Vec<Segment> = segments.iter().map(|s| (*s).clone()).collect();
                        // A page of a table filled page by page: its frame ends where it does.
                        let printed = find_paged(le.images, &all).and_then(|p| p.heights.printed.get(content.from).copied());
                        if let (Some(page), Some(printed)) = (part.first_mut(), printed) {
                            page.height = printed;
                        }
                        if let Some((_, footer)) = next {
                            out.turned |= printed.is_some() && part.iter().all(|s| s.items.is_empty());
                            // One with page or column variables goes on with them starting over.
                            // The rest, with the page footers given since the last band printed,
                            // kept where it was filled.
                            let tail = match refilled {
                                Some(tail) => tail,
                                None => content.after(k).map(|rest| keep_rest(le.images, rest)).unwrap_or_default(),
                            };
                            let mut cont = freeze(el, None);
                            cont.kind = ElementKind::Content { segments: tail, framed };
                            rest.push(cont);
                            // Jasper prints it right after the last band that fits: the last one
                            // given before the next band, else the last one of all.
                            let footer = footer.or(content.last_footer());
                            part.extend(footer.map(|f| Segment { footer: false, ..f.clone() }));
                        }
                        // Its values evaluated later wait for its last page (see `Settle`).
                        if let Some(r) = find_refill(le.images, &all).filter(|r| !r.delayed.items.is_empty()) {
                            if next.is_some() {
                                let mut indexes = content.band_indexes();
                                let mut waiting = Vec::new();
                                for (pos, (i, _)) in indexes.by_ref().take(k).enumerate() {
                                    waiting.extend(r.delayed.of(i).map(|item| (pos, item, r.delayed.key(i, item, None))));
                                }
                                // The page footer printed after them, for the page ending before
                                // the next band.
                                if let Some((cut, footer)) = indexes.next() {
                                    if let Some(f) = footer.or(content.last_footer_index()) {
                                        let cut = Some(r.delayed.bands[cut]);
                                        waiting.extend(r.delayed.of(f).map(|item| (k, item, r.delayed.key(f, item, cut))));
                                    }
                                }
                                if !waiting.is_empty() {
                                    r.settle.wait();
                                    m.waiting = Some((r.settle.clone(), waiting));
                                }
                            } else if r.settle.waits() {
                                m.settles = Some((r.settle.clone(), content.all.clone(), r.delayed.clone()));
                            }
                        }
                        m.content = Some(Arc::new(part));
                        h = a - y;
                    }
                    // Elements stretching with their container end at the cut.
                    _ if el.stretch_type != StretchType::NoStretch => h = a - y,
                    _ => {
                        rest.push(freeze(el, m.text.take()));
                        continue;
                    }
                }
            }
            // printWhenDetailOverflows prints an element that ended on this page again where the
            // band continues; one that continues there is not printed twice (JasperReports
            // reprints only what is already printed whole: JRFillFrame, JRFillTextField.prepare).
            if el.print_when_detail_overflows && rest.len() == continued {
                reprint.push(freeze(el, m.text.clone()));
            }
        }
        if let Some(table) = el.hints.as_ref().filter(|_| matches!(el.kind, ElementKind::Text(_))).and_then(|h| h.table_mark()) {
            out.items.push(Laid { item: table.item(x, y, w, h), deferred: None });
        }
        if let Some(link) = &el.link {
            if let Some(info) = link_info(le, link, x, y, w, h)? {
                out.items.push(Laid { item: PrintItem::Link(Arc::new(info)), deferred: None });
            }
        }
        match &el.kind {
            ElementKind::Text(te) => {
                le.fonts.enter_paragraph(el);
                let paragraph = le.fonts.paragraph_of(el);
                // Styled when its value is evaluated: its background and borders are drawn then.
                let later = later_style(el).is_some();
                let styled_later = |part: StyledPart| DeferredText {
                    what: Deferred::Text(Box::new(te.clone())),
                    paragraph: paragraph.clone(),
                    forecolor: el.forecolor,
                    back: None,
                    x,
                    y,
                    w,
                    h,
                    time: EvaluationTime::Now,
                    group: None,
                    auto: None,
                    tag: el.tag,
                    hints: el.hints.clone(),
                    data: false,
                    styled: Some(Box::new(((**el).clone(), part))),
                };
                let (time, group) = match &te.content {
                    TextContent::Expression { evaluation_time, evaluation_group, .. } => {
                        (*evaluation_time, evaluation_group.clone())
                    }
                    _ => (EvaluationTime::Now, None),
                };
                if later {
                    let deferred = DeferredText { time, group: group.clone(), ..styled_later(StyledPart::Background) };
                    out.items.push(Laid { item: PrintItem::Group(Vec::new()), deferred: Some(deferred) });
                } else if el.mode == Mode::Opaque {
                    out.items.push(Laid {
                        item: PrintItem::Rect { x, y, w, h, fill: Some(el.backcolor), stroke: None, radius: 0.0, path: false },
                        deferred: None,
                    });
                }
                match m.text.take() {
                    Some(text) => {
                        let back = (el.mode == Mode::Opaque).then_some(el.backcolor);
                        let item = if le.images.skip_cells && te.field.is_none() {
                            text_item(le.fonts, te, el.forecolor, x, y, w, h, &text, true).0
                        } else {
                            let (item, printed) = text_item_with_cell(le.fonts, te, el.forecolor, x, y, w, h, &text);
                            let value = TextValue { text, number: m.number, pattern: m.pattern.take() };
                            let item =
                                tagged(cell_item(le.fonts, te, el.forecolor, back, x, y, w, h, &value, item, printed), el.tag);
                            hinted(item, el.hints.as_deref(), le.scope, le.env)?
                        };
                        out.items.push(Laid { item, deferred: None });
                    }
                    None => {
                        let placeholder = PrintText {
                            face: le.fonts.resolve(&te.style.font),
                            size: te.style.font.size,
                            color: el.forecolor,
                            underline: false,
                            strike: false,
                            lines: Vec::new(),
                            standard: None,
                            halign: te.style.halign,
                        };
                        out.items.push(Laid {
                            item: PrintItem::Text(placeholder),
                            deferred: Some(DeferredText {
                                what: Deferred::Text(Box::new(te.clone())),
                                paragraph: paragraph.clone(),
                                forecolor: el.forecolor,
                                back: (el.mode == Mode::Opaque).then_some(el.backcolor),
                                x,
                                y,
                                w,
                                h,
                                time,
                                group: group.clone(),
                                auto: None,
                                tag: el.tag,
                                hints: el.hints.clone(),
                                data: false,
                                styled: later.then(|| Box::new(((**el).clone(), StyledPart::Text))),
                            }),
                        });
                    }
                }
                if later {
                    let deferred = DeferredText { time, group, ..styled_later(StyledPart::Borders) };
                    out.items.push(Laid { item: PrintItem::Group(Vec::new()), deferred: Some(deferred) });
                } else {
                    box_items(&te.boxed, x, y, w, h, &mut out.items);
                }
            }
            ElementKind::Line { direction, pen } => {
                let mark = open_mark(
                    &mut out.items,
                    el,
                    Shape::Line { pen: *pen, top_down: *direction == LineDirection::TopDown },
                    None,
                    x,
                    y,
                    w,
                    h,
                );
                // Jasper draws 1pt-thin lines along the element's center edge.
                let item = if w <= 1.0 && h > 1.0 {
                    PrintItem::Line { x1: x + 0.5, y1: y, x2: x + 0.5, y2: y + h, pen: *pen }
                } else if h <= 1.0 {
                    PrintItem::Line { x1: x, y1: y + 0.5, x2: x + w, y2: y + 0.5, pen: *pen }
                } else if *direction == LineDirection::TopDown {
                    PrintItem::Line { x1: x, y1: y, x2: x + w, y2: y + h, pen: *pen }
                } else {
                    PrintItem::Line { x1: x, y1: y + h, x2: x + w, y2: y, pen: *pen }
                };
                if pen.width > 0.0 {
                    out.items.push(Laid { item, deferred: None });
                }
                close_mark(&mut out.items, mark);
            }
            ElementKind::Rectangle { radius, pen } => {
                let stroke = (pen.width > 0.0).then_some(*pen);
                let mark = open_mark(&mut out.items, el, Shape::Rectangle(stroke), None, x, y, w, h);
                out.items.push(Laid {
                    item: PrintItem::Rect {
                        x,
                        y,
                        w,
                        h,
                        fill: (el.mode == Mode::Opaque).then_some(el.backcolor),
                        stroke,
                        radius: *radius,
                        path: true,
                    },
                    deferred: None,
                });
                close_mark(&mut out.items, mark);
            }
            ElementKind::Ellipse { pen } => {
                let stroke = (pen.width > 0.0).then_some(*pen);
                let mark = open_mark(&mut out.items, el, Shape::Ellipse(stroke), None, x, y, w, h);
                out.items.push(Laid {
                    item: PrintItem::Ellipse { x, y, w, h, fill: (el.mode == Mode::Opaque).then_some(el.backcolor), stroke },
                    deferred: None,
                });
                close_mark(&mut out.items, mark);
            }
            ElementKind::Frame { boxed, children } => {
                // An icon label printed taller than it asked to be (stretched with its container)
                // or cut places its fields again for the height it has: JasperReports fills the
                // component after giving it its final height.
                if let (Some((settings, prepared)), Some((_, label, icon))) = (&m.icon_label, crate::iconlabel::of(children)) {
                    if (h - prepared.height).abs() > 1e-3 {
                        let fields = icon_label_children(*settings, prepared, boxed, label, icon, w, h);
                        m.children = Some(layout_elements(le, &fields, h, None)?);
                    }
                }
                // A frame its container stretched taller than its content stretches the children
                // that follow its height, and moves those fixed to its bottom
                // (JRFillFrame.stretchElementToHeight): they are laid out again for that height.
                // Subreports, tables, lists and crosstabs are not filled a second time.
                if frame_split.is_none() && m.icon_label.is_none() && h > natural[i] + 1e-3 && follows_frame_height(children) {
                    let (top, bottom) = (boxed.padding.top, boxed.padding.bottom);
                    le.min_height = (h - top - bottom).max(0.0);
                    m.children = Some(layout_elements(le, children, (el.height - top - bottom).max(0.0), None)?);
                }
                let frame_box = frame_split.as_ref().map(|f| f.1).unwrap_or(*boxed);
                let mark = open_mark(&mut out.items, el, Shape::Frame, Some(frame_box), x, y, w, h);
                if el.mode == Mode::Opaque {
                    out.items.push(Laid {
                        item: PrintItem::Rect { x, y, w, h, fill: Some(el.backcolor), stroke: None, radius: 0.0, path: false },
                        deferred: None,
                    });
                }
                let (inner, frame_box) = match frame_split.take() {
                    Some((inner, b)) => (Some(inner), b),
                    None => (m.children.take(), *boxed),
                };
                // Exporters offset a frame's elements by its left and top padding
                // (JRAbstractExporter.setFrameElementsOffset); an icon label's fields are
                // already placed inside its padding.
                let (dx, dy) = match crate::iconlabel::of(children) {
                    Some(_) => (x, y),
                    None => (x + frame_box.padding.left, y + frame_box.padding.top),
                };
                if let Some(inner) = inner {
                    out.has_break |= inner.has_break;
                    out.turned |= inner.turned;
                    out.page_break |= inner.page_break;
                    out.ignored_break |= inner.ignored_break;
                    out.asks_again |= inner.asks_again;
                    out.settled.extend(inner.settled);
                    for mut laid in inner.items {
                        translate(&mut laid.item, dx, dy);
                        if let Some(d) = &mut laid.deferred {
                            d.x += dx;
                            d.y += dy;
                        }
                        out.items.push(laid);
                    }
                }
                box_items(&frame_box, x, y, w, h, &mut out.items);
                close_mark(&mut out.items, mark);
            }
            ElementKind::Image(img) => {
                let (x, w) = m.image_box.map_or((x, w), |(dx, iw)| (x + dx, iw));
                let shape = Shape::Image { data: m.image.clone(), scale: img.scale, halign: img.halign, valign: img.valign };
                let mark = open_mark(&mut out.items, el, shape, Some(img.boxed), x, y, w, h);
                // The image's tooltip is what it shows, in words.
                if let Some(e) = &img.tooltip {
                    let said = eval(e, le.scope, le.env)?;
                    if let (false, PrintItem::Element(info)) = (matches!(said, Value::Null), &mut out.items[mark].item) {
                        Arc::make_mut(info).alt = Some(said.to_java_string());
                    }
                }
                if el.mode == Mode::Opaque {
                    out.items.push(Laid {
                        item: PrintItem::Rect { x, y, w, h, fill: Some(el.backcolor), stroke: None, radius: 0.0, path: false },
                        deferred: None,
                    });
                }
                if let Some(data) = m.image.take() {
                    out.items.push(Laid { item: place_image(img, data, x, y, w, h), deferred: None });
                }
                box_items(&img.boxed, x, y, w, h, &mut out.items);
                close_mark(&mut out.items, mark);
            }
            ElementKind::Subreport(_) | ElementKind::Table(_) | ElementKind::List(_) | ElementKind::Content { .. } => {
                // JasperReports puts a subreport's elements on the page itself; tables and lists
                // with content are printed in a frame as tall as the content.
                let held = m.content.take();
                let content = held.as_ref().map(|c| rest_of(le.images, c));
                if let (Some(c), Some(rest), None, None) = (&held, &content, &m.waiting, &m.settles) {
                    // Printed to its end on this page, after parts on pages before.
                    if let Some(r) = find_refill(le.images, c).filter(|r| r.settle.waits()) {
                        m.settles = Some((r.settle.clone(), rest.all.clone(), r.delayed.clone()));
                    }
                }
                out.settled.extend(m.settles.take());
                let printed = || content.iter().flat_map(|c| c.iter()).filter(|s| !s.footer);
                let content_h = match &content {
                    Some(c) => c.height(),
                    None => flow_height(std::iter::empty()),
                };
                let has_items = printed().any(|s| !s.items.is_empty());
                // A table or list styled with a box or a background: its frame takes them, the
                // content inside its padding, the box drawn over the content
                // (SubreportFillComponent.fill, BaseFillList, JRPdfExporter.exportFrame).
                let framed = m.component_box.filter(|_| printed().next().is_some());
                let (dx, dy) = framed.map_or((0.0, 0.0), |b| (b.boxed.padding.left, b.boxed.padding.top));
                let mark = match framed {
                    Some(b) => {
                        let (fw, fh) = (b.width, content_h + b.vertical_padding());
                        let mark = open_mark(&mut out.items, el, Shape::Frame, Some(b.boxed), x, y, fw, fh);
                        if el.mode == Mode::Opaque {
                            out.items.push(Laid {
                                item: PrintItem::Rect {
                                    x,
                                    y,
                                    w: fw,
                                    h: fh,
                                    fill: Some(el.backcolor),
                                    stroke: None,
                                    radius: 0.0,
                                    path: false,
                                },
                                deferred: None,
                            });
                        }
                        Some(mark)
                    }
                    None => (is_framed(&el.kind) && has_items)
                        .then(|| open_mark(&mut out.items, el, Shape::Frame, None, x, y, w, content_h)),
                };
                let mut top = y + dy;
                let (settle, waiting) = m.waiting.take().unzip();
                let mut waiting = waiting.unwrap_or_default().into_iter().peekable();
                for (pos, seg) in printed().filter(|_| !le.measure).enumerate() {
                    for (n, item) in seg.items.iter().enumerate() {
                        if let Some((_, _, key)) = waiting.next_if(|w| (w.0, w.1) == (pos, n)) {
                            // Drawn when the content ends (see `Settle`), in the box of its text,
                            // else of its band.
                            let (bx, by, bw, bh) = match item {
                                PrintItem::Cell(info, _) => (info.x, info.y, info.w, info.h),
                                _ => (0.0, 0.0, w.max(framed.map_or(0.0, |b| b.width)), seg.height),
                            };
                            let printed = item.clone();
                            let what = FromLastFill { settle: settle.clone().unwrap_or_default(), key, printed, at: (bx, by) };
                            let later = DeferredText {
                                what: Deferred::Content(Box::new(what)),
                                paragraph: None,
                                forecolor: el.forecolor,
                                back: None,
                                x: x + dx + bx,
                                y: top + by,
                                w: bw,
                                h: bh,
                                time: EvaluationTime::Band,
                                group: None,
                                auto: None,
                                tag: None,
                                hints: None,
                                data: false,
                                styled: None,
                            };
                            out.items.push(Laid { item: PrintItem::Group(Vec::new()), deferred: Some(later) });
                            continue;
                        }
                        let mut item = item.clone();
                        translate(&mut item, x + dx, top);
                        out.items.push(Laid { item, deferred: None });
                    }
                    top += seg.height;
                }
                if let Some(b) = framed {
                    box_items(&b.boxed, x, y, b.width, content_h + b.vertical_padding(), &mut out.items);
                }
                if let Some(mark) = mark {
                    close_mark(&mut out.items, mark);
                }
            }
            ElementKind::Chart(ch) => {
                let mark = open_mark(&mut out.items, el, Shape::Picture { symbol: None }, Some(ch.boxed), x, y, w, h);
                if ch.evaluation_time == EvaluationTime::Now {
                    let items = match &ch.dataset.run {
                        Some(run) => chart_over_run(ch, run, le.scope, le.env, le.fonts, le.images, x, y, w, h)?,
                        None => {
                            let texts = chart_texts(ch, le.scope, le.env)?;
                            let alt = chart_alt(ch, le.scope, le.env)?;
                            crate::chart::render_described(
                                ch,
                                le.charts,
                                &texts,
                                alt.as_deref(),
                                le.fonts,
                                le.env.locale,
                                x,
                                y,
                                w,
                                h,
                            )
                        }
                    };
                    out.items.push(Laid { item: PrintItem::Group(items), deferred: None });
                } else {
                    out.items.push(Laid {
                        item: PrintItem::Group(Vec::new()),
                        deferred: Some(DeferredText {
                            what: Deferred::Chart(ch.clone()),
                            paragraph: None,
                            forecolor: el.forecolor,
                            back: None,
                            x,
                            y,
                            w,
                            h,
                            time: ch.evaluation_time,
                            group: ch.evaluation_group.clone(),
                            auto: None,
                            tag: None,
                            hints: None,
                            data: false,
                            styled: None,
                        }),
                    });
                }
                box_items(&ch.boxed, x, y, w, h, &mut out.items);
                close_mark(&mut out.items, mark);
            }
            ElementKind::Barcode(bc) => {
                // The size of the barcode's picture in points (barcode4j works in mm).
                let unit = match bc.symbology {
                    Symbology::Qr { .. } | Symbology::Barbecue { .. } => 1.0,
                    _ => 72.0 / 25.4,
                };
                let symbol = m.symbol.as_ref().map(|s| (s.width * unit, s.height * unit));
                let mark = open_mark(&mut out.items, el, Shape::Picture { symbol }, Some(bc.boxed), x, y, w, h);
                // JasperReports draws no background behind a Barbecue barcode (which paints its
                // own white).
                if el.mode == Mode::Opaque && !matches!(bc.symbology, Symbology::Barbecue { .. }) {
                    out.items.push(Laid {
                        item: PrintItem::Rect { x, y, w, h, fill: Some(el.backcolor), stroke: None, radius: 0.0, path: false },
                        deferred: None,
                    });
                }
                if let Some(sym) = m.symbol.take() {
                    place_symbol(le.fonts, bc, el, sym, x, y, &mut out.items);
                }
                box_items(&bc.boxed, x, y, w, h, &mut out.items);
                close_mark(&mut out.items, mark);
            }
            ElementKind::Crosstab(_) | ElementKind::CrosstabRest(_) => {
                if let Some((at, room)) = m.crosstab.take() {
                    render_crosstab(le, &at, room.unwrap_or(f32::INFINITY), el, x, y, &mut out.items)?;
                }
            }
            // Where breaks do not apply, whoever lays the band out is told that it has some.
            ElementKind::Break | ElementKind::ColumnBreak => out.ignored_break |= !breaks.on,
            ElementKind::Unsupported(_) => {}
        }
    }
    le.breaks = breaks;
    if let Some(last) = elements.len().checked_sub(1) {
        rebox(&mut rest[boxed_from.0..], &mut reprint[boxed_from.1..], boxes[last], &measured[last]);
    }
    // 4b. Where the band continues, an element group is still measured against all of its
    // elements as designed, those already printed in full included (JasperReports keeps them,
    // not to be printed): they go along as placeholders.
    left.push((rest.len(), reprint.len()));
    if limit.is_some() && !rest.is_empty() {
        let followed: Vec<String> = rest
            .iter()
            .chain(reprint.iter())
            .filter_map(|e| {
                let (path, bottom, _) = crate::model::element_group(e.key.as_deref());
                let follows = match e.stretch_type {
                    StretchType::RelativeToTallestObject => true,
                    StretchType::ContainerBottom => bottom,
                    _ => false,
                };
                follows.then(|| path.to_string())
            })
            .collect();
        for (i, el) in elements.iter().enumerate() {
            let continues = left[i] != left[i + 1];
            if !continues && followed.iter().any(|g| in_group(groups[i].0, g)) {
                rest.push(placeholder(el));
            }
        }
    }
    if limit.is_some() {
        if !rest.is_empty() {
            out.rest_reprints = !reprint.is_empty();
            rest.extend(reprint);
        }
        out.rest = Some(rest);
    }
    Ok(out)
}

/// Content this tall has a page break in it: no page has room for it whole (see
/// `Filler::unbounded_break`).
const BROKEN_HEIGHT: f32 = 10_000_000.0;

/// Whether an element of the band above `elements[idx]`, in JasperReports' order (from the top
/// down), prints.
fn prints_above(
    idx: usize,
    elements: &[&Element],
    resolved: &[(std::borrow::Cow<Element>, Option<bool>)],
    le: &LayoutEnv,
) -> Result<bool> {
    for (k, el) in elements.iter().enumerate() {
        if el.y > elements[idx].y || (el.y == elements[idx].y && k >= idx) {
            continue;
        }
        let prints = match (resolved[k].1, &el.print_when) {
            (Some(visible), _) => visible,
            (None, Some(e)) => condition(&eval(e, le.scope, le.env)?, le.env)?,
            (None, None) => true,
        };
        if prints {
            return Ok(true);
        }
    }
    Ok(false)
}

fn is_break(el: &Element) -> bool {
    matches!(el.kind, ElementKind::Break | ElementKind::ColumnBreak)
}

/// Whether JasperReports asks an element for room again where the band goes on, even when it is
/// already printed: `JRFillSubreport`, `JRFillFrame` and `JRFillCrosstab` look at the room left
/// before they look at whether they are done (their `prepare`).
fn asks_again(el: &Element) -> bool {
    match &el.kind {
        ElementKind::Subreport(_) | ElementKind::Content { framed: false, .. } => el.height > 0.0,
        ElementKind::Crosstab(_) | ElementKind::CrosstabRest(_) => el.height > 0.0,
        ElementKind::Frame { boxed, .. } => el.height - boxed.padding.top - boxed.padding.bottom > 0.0,
        _ => false,
    }
}

/// Puts what a table or list with a box (`designed`, as it was read) leaves for the next page
/// back in its frame: the component itself as it was read, the rest of its content with the
/// frame's width as worked out on this page (`m`).
fn rebox(rest: &mut [Element], reprint: &mut [Element], designed: Option<crate::table::ComponentBox>, m: &Measured) {
    let Some(designed) = designed else { return };
    for e in rest.iter_mut().chain(reprint.iter_mut()) {
        let b = match e.kind {
            ElementKind::Content { .. } => m.component_box.unwrap_or(designed),
            ElementKind::Table(_) | ElementKind::List(_) => designed,
            _ => continue,
        };
        let kind = std::mem::replace(&mut e.kind, ElementKind::Break);
        e.kind = crate::table::wrap(kind, b, e.height);
    }
}

/// Evaluates a barcode element's code and lays out its symbol (`None` for a null code).
fn barcode_symbol(bc: &BarcodeElement, el: &Element, le: &mut LayoutEnv) -> Result<Option<crate::barcode::Symbol>> {
    let code = match &bc.expr {
        Some(e) => eval(e, le.scope, le.env)?,
        None => return Ok(None),
    };
    if code.is_null() {
        return Ok(None);
    }
    let code = code.to_java_string();
    let p = bc.boxed.padding;
    let symbol = match &bc.symbology {
        Symbology::Qr { level, margin, version } => {
            // Jasper works on whole points here.
            let w = el.width as i32 - (p.left + p.right) as i32;
            let h = el.height as i32 - (p.top + p.bottom) as i32;
            crate::barcode::qr_symbol(&code, *level, *margin, *version, w, h)
        }
        Symbology::Code128 { module_width, text_position, quiet_zone, vertical_quiet_zone } => crate::barcode::code128_symbol(
            &code,
            *module_width,
            el.height as f64,
            *text_position,
            bc.font_size.map(|s| s as f64),
            *quiet_zone,
            *vertical_quiet_zone,
        ),
        Symbology::Linear(spec) => crate::barcode::linear::symbol(spec, &code, el.height as f64, bc.font_size.map(|s| s as f64)),
        Symbology::Ean128 { module_width, text_position, quiet_zone, vertical_quiet_zone, checksum } => {
            crate::barcode::ean128_message(&code, *checksum).and_then(|(data, human)| {
                crate::barcode::code128_layout(
                    &data,
                    Some(&human),
                    *module_width,
                    el.height as f64,
                    *text_position,
                    bc.font_size.map(|s| s as f64),
                    *quiet_zone,
                    *vertical_quiet_zone,
                )
            })
        }
        Symbology::Pdf417 { spec, text_position } => {
            crate::barcode::pdf417_symbol(&code, spec, el.height as f64, *text_position, bc.font_size.map(|s| s as f64))
        }
        Symbology::DataMatrix { module_width, shape } => crate::barcode::datamatrix_symbol(&code, *module_width, *shape),
        Symbology::Barbecue { spec, application_identifier, rotation } => {
            if !crate::barcode::barbecue::TYPES.contains(&spec.kind.as_str()) {
                return Ok(None);
            }
            let mut spec = spec.clone();
            if let Some(e) = application_identifier {
                let ai = eval(e, le.scope, le.env)?;
                spec.application_identifier = (!ai.is_null()).then(|| ai.to_java_string());
            }
            crate::barcode::barbecue::symbol(&spec, &code).map(|s| rotate_symbol(s, *rotation))
        }
        Symbology::Postnet { module_width, short_bar, gap, add_checksum } => {
            let mm = crate::barcode::pt2mm;
            let bar = module_width.map(mm).unwrap_or(0.508);
            crate::barcode::postal::postnet(
                &code,
                *add_checksum,
                bar,
                gap.map(mm).unwrap_or(bar),
                short_bar.map(mm).unwrap_or(1.27),
                el.height as f64,
            )
        }
        Symbology::FourState { usps, module_width, ascender, track, gap, checksum } => {
            let mm = crate::barcode::pt2mm;
            let g = if *usps {
                crate::barcode::postal::FourState {
                    bar: module_width.map(mm).unwrap_or(0.508),
                    gap: gap.map(mm).unwrap_or(0.635),
                    track: track.map(mm).unwrap_or(1.27),
                    ascender: ascender.map(mm).unwrap_or(1.27),
                    quiet: 3.175,
                    vquiet: 0.7112,
                    fit_height: ascender.is_none() && track.is_none(),
                }
            } else {
                crate::barcode::postal::FourState {
                    bar: module_width.map(mm).unwrap_or(0.53),
                    gap: gap.map(mm).unwrap_or(0.53),
                    track: track.map(mm).unwrap_or(1.25),
                    ascender: ascender.map(mm).unwrap_or(1.8),
                    quiet: 2.0,
                    vquiet: 2.0,
                    fit_height: ascender.is_none() && track.is_none(),
                }
            };
            if *usps {
                crate::barcode::postal::usps(&code, &g, el.height as f64)
            } else {
                crate::barcode::postal::royal_mail(
                    &code,
                    *checksum != crate::barcode::linear::Checksum::Ignore,
                    &g,
                    el.height as f64,
                )
            }
        }
    };
    symbol.map(Some).map_err(|e| Error::eval(format!("barcode `{code}`: {e}")))
}

/// A symbol turned a quarter left or right, or upside down.
fn rotate_symbol(s: crate::barcode::Symbol, rotation: Rotation) -> crate::barcode::Symbol {
    let (w, h) = (s.width, s.height);
    let turn = |[x, y, rw, rh]: [f64; 4]| match rotation {
        Rotation::None => [x, y, rw, rh],
        Rotation::Left => [y, w - x - rw, rh, rw],
        Rotation::Right => [h - y - rh, x, rh, rw],
        Rotation::UpsideDown => [w - x - rw, h - y - rh, rw, rh],
    };
    let (width, height) = match rotation {
        Rotation::Left | Rotation::Right => (h, w),
        _ => (w, h),
    };
    crate::barcode::Symbol { width, height, rects: s.rects.into_iter().map(turn).collect(), texts: s.texts }
}

/// Scales a symbol into its box like Jasper scales the SVG image (RetainShape, top-left).
fn place_symbol(
    fonts: &mut FontSet,
    bc: &BarcodeElement,
    el: &Element,
    sym: crate::barcode::Symbol,
    x: f32,
    y: f32,
    out: &mut Vec<Laid>,
) {
    let p = bc.boxed.padding;
    let (bw, bh) = ((el.width - p.left - p.right).max(0.0) as f64, (el.height - p.top - p.bottom).max(0.0) as f64);
    if sym.width <= 0.0 || sym.height <= 0.0 {
        return;
    }
    let scale = (bw / sym.width).min(bh / sym.height);
    let (ox, oy) = (x + p.left, y + p.top);
    // QR codes take the element's color; barcode4j draws black.
    let color = match bc.symbology {
        Symbology::Qr { .. } => el.forecolor,
        _ => Color::BLACK,
    };
    // Human-readable text: JasperReports draws the SVG text as glyph outlines, centered on
    // its anchor with fractional advances.
    let mut path = Vec::new();
    for t in &sym.texts {
        let spec = FontSpec {
            name: bc.font_name.clone().unwrap_or_else(|| "Helvetica".into()),
            size: t.size as f32,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            pdf_font: None,
        };
        let id = fonts.resolve(&spec);
        let face = fonts.face(id);
        let upem = face.units_per_em as f64;
        let advances: Vec<f64> = t
            .text
            .chars()
            .map(|c| if c.is_control() { 0.0 } else { face.advance(face.glyph(c)) as f64 * t.size / upem })
            .collect();
        // SVG textLength with lengthAdjust="spacing", as Batik does it: glyph positions are
        // scaled about the first one so that the ink of the last glyph ends at the given length.
        let n = advances.len();
        let (start, scale) = match t.length {
            Some(len) if n > 1 => {
                let natural: f64 = advances.iter().sum();
                let last = t.text.chars().last().unwrap_or(' ');
                let last_w = face.glyph_x_max(last) * t.size / upem;
                (t.x - len / 2.0, (len - last_w) / (natural - advances[n - 1]))
            }
            Some(len) => (t.x - len / 2.0, 1.0),
            None => (t.x - advances.iter().sum::<f64>() / 2.0, 1.0),
        };
        let mut prefix = 0.0;
        for (c, adv) in t.text.chars().zip(&advances) {
            face.glyph_outline(c, t.size, start + prefix * scale, t.y, &mut path);
            prefix += adv;
        }
    }
    let (mut oy, mut scale) = (oy, scale);
    if let Symbology::Barbecue { .. } = bc.symbology {
        // JasperReports draws the barcode into a form scaled by a factor iText writes with two
        // decimals (five below 1), from the form's bottom edge.
        let digits = if scale >= 1.0 { 100.0 } else { 100_000.0 };
        let written = (scale * digits).round() / digits;
        oy += (sym.height * (scale - written)) as f32;
        scale = written;
        // Barbecue paints its spaces and quiet zones white.
        out.push(Laid {
            item: PrintItem::Rect {
                x: ox,
                y: oy,
                w: (sym.width * scale) as f32,
                h: (sym.height * scale) as f32,
                fill: Some(Color::WHITE),
                stroke: None,
                radius: 0.0,
                path: false,
            },
            deferred: None,
        });
    }
    let (rects, path) = match bc.symbology {
        Symbology::Qr { .. } | Symbology::Barbecue { .. } => (sym.rects, path),
        _ => snap_like_jasper(sym.rects, path, sym.height),
    };
    out.push(Laid {
        item: PrintItem::Shapes { x: ox, y: oy, scale, color, rects: Arc::new(rects), path: Arc::new(path) },
        deferred: None,
    });
}

/// JasperReports draws barcode4j's SVG into a PDF form whose units are 96-dpi pixels, and iText
/// writes each coordinate there with 2 decimals. Snapping our millimetre geometry to the same grid
/// puts every bar edge exactly where Jasper's lands, so they anti-alias the same way.
fn snap_like_jasper(rects: Vec<[f64; 4]>, path: Vec<PathOp>, height_mm: f64) -> (Vec<[f64; 4]>, Vec<PathOp>) {
    const PX_PER_MM: f64 = 96.0 / 25.4;
    let h = height_mm * PX_PER_MM;
    let round2 = |v: f64| (v * 100.0).round() / 100.0;
    let sx = |x: f64| round2(x * PX_PER_MM) / PX_PER_MM;
    // The form's y axis points up from its bottom edge.
    let sy = |y: f64| (h - round2(h - y * PX_PER_MM)) / PX_PER_MM;
    let rects = rects
        .into_iter()
        .map(|[x, y, w, hh]| {
            let (x0, x1, y0, y1) = (sx(x), sx(x + w), sy(y), sy(y + hh));
            [x0, y0, x1 - x0, y1 - y0]
        })
        .collect();
    let path = path
        .into_iter()
        .map(|op| match op {
            PathOp::Move(x, y) => PathOp::Move(sx(x), sy(y)),
            PathOp::Line(x, y) => PathOp::Line(sx(x), sy(y)),
            PathOp::Quad(a, b, x, y) => PathOp::Quad(sx(a), sy(b), sx(x), sy(y)),
            PathOp::Cubic(a, b, c, d, x, y) => PathOp::Cubic(sx(a), sy(b), sx(c), sy(d), sx(x), sy(y)),
            PathOp::Close => PathOp::Close,
        })
        .collect();
    (rects, path)
}

/// Subreports nested deeper than this are reported as an error (a template including itself).
const MAX_SUBREPORT_DEPTH: usize = 8;

/// Most subreports, tables and lists filled in one render: enough for a subreport on each of
/// hundreds of thousands of rows, while a template that nests ten copies of itself per level
/// stops instead of running for hours.
const MAX_SUBREPORT_RUNS: usize = 500_000;

fn count_run(le: &mut LayoutEnv, what: &str) -> Result<()> {
    check_time(le.images)?;
    le.images.runs += 1;
    if le.images.runs > MAX_SUBREPORT_RUNS {
        return Err(Error::Unsupported(format!(
            "{what}: more than {MAX_SUBREPORT_RUNS} subreports, tables and lists filled in one report"
        )));
    }
    Ok(())
}

/// A subreport return value to apply: (variable, calculation, value).
type Returned = (String, Calculation, Value);

/// Fills a subreport element: its content as segments, and its return values.
///
/// Also whether it has a break that did not apply where it is printed.
fn run_subreport(le: &mut LayoutEnv, sr: &SubreportElement) -> Result<(Shared, Vec<Returned>, bool)> {
    let location = match &sr.expr {
        Some(e) => eval(e, le.scope, le.env)?,
        None => return Ok((Default::default(), Vec::new(), false)),
    };
    let location = match location {
        Value::Str(s) => s,
        Value::Null => return Ok((Default::default(), Vec::new(), false)),
        other => return Err(Error::eval(format!("subreport expression returned {}", other.type_name()))),
    };
    if le.images.depth >= MAX_SUBREPORT_DEPTH {
        return Err(Error::Unsupported(format!("subreport `{location}`: nested more than {MAX_SUBREPORT_DEPTH} levels")));
    }
    let report = le.images.load_report(&location)?;

    let mut params = HashMap::new();
    if let Some(e) = &sr.parameters_map {
        if let Value::Json(map) = eval(e, le.scope, le.env)? {
            if let Some(obj) = map.as_object() {
                for (k, v) in obj {
                    let class = report.parameters.iter().find(|p| &p.name == k).map(|p| p.class).unwrap_or(JavaType::Object);
                    params.insert(k.clone(), crate::data::json_to_value(v, class)?);
                }
            }
        }
    }
    for (name, e) in &sr.parameters {
        params.insert(name.clone(), eval(e, le.scope, le.env)?);
    }
    params.entry("REPORT_LOCALE".into()).or_insert_with(|| le.scope.param("REPORT_LOCALE").unwrap_or_default());
    params.entry("REPORT_TIME_ZONE".into()).or_insert_with(|| le.scope.param("REPORT_TIME_ZONE").unwrap_or_default());
    inherit_hyphenation(&mut params, &report, le.scope);

    let connection = le.images.connection.clone();
    let records = match (&sr.data_source, sr.connection, connection, &report.query) {
        (None, true, Some(conn), Some(_)) => {
            let env = EvalEnv { locale: le.env.locale, groovy: report.language == Language::Groovy, now: le.env.now };
            query_records(&report, &params, &conn, &env, rows_left(le.images))?
        }
        _ => {
            let rows = match &sr.data_source {
                Some(e) => match eval(e, le.scope, le.env)? {
                    Value::Json(j) => j,
                    Value::Null => Arc::new(serde_json::Value::Array(Vec::new())),
                    other => {
                        return Err(Error::eval(format!("subreport data source is a {}, expected a list", other.type_name())))
                    }
                },
                None => Arc::new(serde_json::Value::Array(Vec::new())),
            };
            crate::data::records_from_json(&report, &rows)?
        }
    };
    let env = EvalEnv { locale: le.env.locale, groovy: report.language == Language::Groovy, now: le.env.now };

    count_run(le, &location)?;
    let returned = |vars: &HashMap<String, Value>| -> Vec<Returned> {
        sr.returns.iter().map(|r| (r.to.clone(), r.calculation, vars.get(&r.from).cloned().unwrap_or(Value::Null))).collect()
    };
    if fills_by_page(&report) || (le.breaks.on && turns_pages(&report)) {
        let (content, vars) = fill_by_page(le, report, records, params)?;
        return Ok((content, returned(&vars), false));
    }
    let summary_only = !refills(&report) && summary_alone_differs(&report);
    let first_cut = !refills(&report) && !summary_only;
    let kept = params.clone();
    le.images.depth += 1;
    let filled = fill_flow(&report, &records, params, le.fonts, le.images, &env, true);
    le.images.depth -= 1;
    let Flowed { segments, vars, delayed, broken, .. } = filled?;
    if broken && le.breaks.on {
        // A subreport in it breaks the page: only a fill page by page follows that.
        let (content, vars) = fill_by_page(le, report, records, kept)?;
        return Ok((content, returned(&vars), false));
    }
    let source = Refill {
        report,
        records,
        params: kept,
        locale: le.env.locale.clone(),
        now: le.env.now,
        alone: true,
        summary_only,
        first_cut,
    };
    let delayed = if first_cut { Delayed::default() } else { delayed };
    Ok((content(le.images, segments, Some(source), delayed), returned(&vars), broken))
}

/// Fills a subreport or table a page at a time (see [`fill_paged`]), first as if all of it went
/// on one page: it is filled again where it is cut. Its content and final variables.
fn fill_by_page(
    le: &mut LayoutEnv,
    report: Arc<Report>,
    records: Vec<Record>,
    params: HashMap<String, Value>,
) -> Result<(Shared, HashMap<String, Value>)> {
    let env = EvalEnv { locale: le.env.locale, groovy: report.language == Language::Groovy, now: le.env.now };
    let breaks = le.breaks;
    le.images.depth += 1;
    let whole = Rooms { given: &[], then: f32::INFINITY, breaks };
    let filled = fill_paged(&report, &records, params.clone(), le.fonts, le.images, &env, whole);
    le.images.depth -= 1;
    let (segments, heights, vars) = filled?;
    let source = Refill {
        report,
        records,
        params,
        locale: le.env.locale.clone(),
        now: le.env.now,
        alone: false,
        summary_only: false,
        first_cut: false,
    };
    let content = Arc::new(segments);
    let heights = Arc::new(heights);
    keep_paged(le.images, &content, Paged { source: Arc::new(source), rooms: Vec::new(), then: None, breaks, heights });
    Ok((content, vars))
}

/// Whether a subreport or table ends pages of its own accord, or prints something on each.
fn turns_pages(report: &Report) -> bool {
    has_breaks(report) || groups::ask_of_pages(report)
}

/// Whether a report has a `<break>` in its bands (one in its subreports shows when they are
/// filled).
fn has_breaks(report: &Report) -> bool {
    any_element(report, &|e| is_break(e))
}

/// Whether an element of the report's bands, in frames too, is what `is` looks for.
fn any_element(report: &Report, is: &dyn Fn(&Element) -> bool) -> bool {
    fn any(elements: &[Element], is: &dyn Fn(&Element) -> bool) -> bool {
        elements.iter().any(|e| is(e) || matches!(&e.kind, ElementKind::Frame { children, .. } if any(children, is)))
    }
    let r = report;
    let groups = r.groups.iter().flat_map(|g| g.header.iter().chain(&g.footer));
    [&r.title, &r.summary, &r.no_data].into_iter().flatten().chain(&r.detail).chain(groups).any(|b| any(&b.elements, is))
}

// ---------------------------------------------------------------------------------------------
// Crosstabs

/// Evaluates bucket and measure expressions on one row of a crosstab's data.
struct RecordScope<'a> {
    record: &'a Record,
    fields: &'a [Field],
    params: Option<&'a HashMap<String, Value>>,
    /// The variables of the row's dataset as they were once the row was added to them, by
    /// name (`None`: not known).
    vars: Option<(&'a [Value], &'a HashMap<String, usize>)>,
    outer: &'a dyn Scope,
}

impl Scope for RecordScope<'_> {
    fn field(&self, name: &str) -> Result<Value> {
        if !self.fields.iter().any(|f| f.name == name) {
            return Err(Error::eval(format!("field `{name}` is not declared")));
        }
        Ok(self.record.get(name).cloned().unwrap_or(Value::Null))
    }
    fn param(&self, name: &str) -> Result<Value> {
        match self.params.and_then(|p| p.get(name)) {
            Some(v) => Ok(v.clone()),
            None => self.outer.param(name),
        }
    }
    fn variable(&self, name: &str) -> Result<Value> {
        match self.vars {
            Some((vars, index)) => match index.get(name).and_then(|&i| vars.get(i)) {
                Some(v) => Ok(v.clone()),
                // The report's own rows: what is not kept per row (`PAGE_NUMBER`) as it is now.
                None if self.params.is_none() => self.outer.variable(name),
                None => Err(Error::eval(format!("variable `{name}` is not declared in the crosstab's dataset"))),
            },
            None => Err(Error::eval(format!("variable `{name}` cannot be used in crosstab buckets or measures"))),
        }
    }
}

/// Evaluates the contents of a crosstab cell or header: measures of the cell, bucket values of
/// its groups, and the crosstab's parameters.
struct CellScope<'a> {
    filled: &'a crate::crosstab::Filled,
    row: &'a [Value],
    column: &'a [Value],
    outer: &'a dyn Scope,
    /// `ROW_COUNT` and `COLUMN_COUNT` of the cell: how many detail rows (columns) of the grid
    /// come up to its first one, totals not counted (`JRFillCrosstab.computeCounts`). `None`
    /// where JasperReports sets them to null: the header cell, row headers for the columns,
    /// column headers for the rows, and order-by expressions.
    counts: (Option<usize>, Option<usize>),
}

impl<'a> CellScope<'a> {
    fn new(filled: &'a crate::crosstab::Filled, row: &'a [Value], column: &'a [Value], outer: &'a dyn Scope) -> Self {
        CellScope { filled, row, column, outer, counts: (None, None) }
    }
}

impl Scope for CellScope<'_> {
    fn field(&self, name: &str) -> Result<Value> {
        Err(Error::eval(format!("field `{name}` cannot be used in a crosstab cell; use a measure")))
    }
    fn param(&self, name: &str) -> Result<Value> {
        match self.filled.params.get(name) {
            Some(v) => Ok(v.clone()),
            None => self.outer.param(name),
        }
    }
    fn variable(&self, name: &str) -> Result<Value> {
        let ct = &self.filled.crosstab;
        if let Some(i) = ct.row_groups.iter().position(|g| g.name == name) {
            return Ok(self.row.get(i).cloned().unwrap_or(Value::Null));
        }
        if let Some(j) = ct.column_groups.iter().position(|g| g.name == name) {
            return Ok(self.column.get(j).cloned().unwrap_or(Value::Null));
        }
        // `measure`, `measure_rowGroup_ALL`, `measure_columnGroup_ALL`, `measure_row_column_ALL`.
        for (k, m) in ct.measures.iter().enumerate() {
            let (mut row, mut column) = (self.row, self.column);
            let rest = match name.strip_prefix(m.name.as_str()) {
                Some("") => "",
                Some(r) => match r.strip_prefix('_').and_then(|r| r.strip_suffix("_ALL")) {
                    Some(groups) => groups,
                    None => continue,
                },
                None => continue,
            };
            if !rest.is_empty() {
                let mut ok = false;
                for (i, g) in ct.row_groups.iter().enumerate() {
                    if rest == g.name || rest.starts_with(&format!("{}_", g.name)) {
                        row = &row[..i.min(row.len())];
                        ok = rest == g.name;
                        if !ok {
                            let col_name = &rest[g.name.len() + 1..];
                            if let Some(j) = ct.column_groups.iter().position(|c| c.name == col_name) {
                                column = &column[..j.min(column.len())];
                                ok = true;
                            }
                        }
                        break;
                    }
                }
                if !ok {
                    match ct.column_groups.iter().position(|c| c.name == rest) {
                        Some(j) => column = &column[..j.min(column.len())],
                        None => continue,
                    }
                }
            }
            let value = self.filled.cell_values(row, column).get(k).cloned().unwrap_or(Value::Null);
            if m.percentage {
                let total = self.filled.cell_values(&[], &[]).get(k).cloned().unwrap_or(Value::Null);
                return Ok(percentage(&value, &total, m.class));
            }
            return Ok(value);
        }
        // The crosstab's built-in variables (`JRDesignCrosstab.BUILT_IN_VARIABLES`).
        let count = |n: Option<usize>| n.map_or(Value::Null, |n| Value::Int(n as i32));
        let even = |n: Option<usize>| n.map_or(Value::Null, |n| Value::Bool(n % 2 == 0));
        match name {
            "ROW_COUNT" => Ok(count(self.counts.0)),
            "IS_EVEN_ROW" => Ok(even(self.counts.0)),
            "COLUMN_COUNT" => Ok(count(self.counts.1)),
            "IS_EVEN_COLUMN" => Ok(even(self.counts.1)),
            _ => Err(Error::eval(format!("variable `{name}` is not a measure or group of the crosstab"))),
        }
    }
}

/// `value` as a percentage of `total` (`JRPercentageCalculatorFactory`): `100 * value / total`
/// in the measure's class (whole numbers divide as integers, BigDecimal rounds half up to the
/// value's scale), and zero when the total is zero or missing.
fn percentage(value: &Value, total: &Value, class: JavaType) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    if total.as_f64().is_none_or(|t| t == 0.0) {
        return class.zero();
    }
    match class {
        JavaType::BigDecimal => {
            let (Some(v), Some(t)) = (value.as_decimal(), total.as_decimal()) else { return class.zero() };
            let scaled = v.saturating_mul(rust_decimal::Decimal::from(100));
            let q = scaled.checked_div(t).unwrap_or_default();
            Value::Decimal(q.round_dp_with_strategy(scaled.scale(), rust_decimal::RoundingStrategy::MidpointAwayFromZero))
        }
        JavaType::Integer | JavaType::Short | JavaType::Byte | JavaType::Long | JavaType::BigInteger => {
            let (Some(v), Some(t)) = (value.big_int(), total.big_int().filter(|t| *t != 0)) else { return class.zero() };
            match class {
                JavaType::BigInteger => Value::from_big_int(v * 100 / t).unwrap_or_default(),
                _ => class.coerce(Value::Long((v as i64).wrapping_mul(100).wrapping_div(t as i64))),
            }
        }
        _ => class.coerce(Value::Double(100.0 * value.as_f64().unwrap_or(0.0) / total.as_f64().unwrap_or(1.0))),
    }
}

/// Reads a crosstab's rows, buckets them and aggregates its measures.
fn fill_crosstab(le: &mut LayoutEnv, ct: &CrosstabElement, el: &Element) -> Result<Arc<crate::crosstab::Filled>> {
    use crate::crosstab::{key, leaves, sizes, split_parts, Filled};
    let mut params = HashMap::new();
    for (name, e) in ct.parameters.iter().filter(|(name, _)| !crate::crosstab::is_setting(name)) {
        params.insert(name.clone(), eval(e, le.scope, le.env)?);
    }
    let settings = crate::crosstab::dataset_settings(ct);
    // The rows: a subdataset run's, or those of the report it has taken in so far.
    let mut run_records: Vec<Record> = Vec::new();
    let mut run_params = HashMap::new();
    let mut dataset_fields = Vec::new();
    let mut run_vars: Option<RowVariables> = None;
    let sub = ct.run.is_some();
    if let Some(run) = &ct.run {
        let list = ListElement {
            run: run.clone(),
            contents: Band { height: 0.0, split_type: SplitType::Stretch, print_when: None, elements: Vec::new() },
            across: None,
        };
        let mut report = crate::table::list_report(&list, el.width);
        for (name, e) in &run.parameters {
            run_params.insert(name.clone(), eval(e, le.scope, le.env)?);
        }
        let connection = le.images.connection.clone();
        let records = match (&run.data_source, run.connection, connection, &report.query) {
            (None, true, Some(conn), Some(_)) => query_records(&report, &run_params, &conn, le.env, rows_left(le.images))?,
            _ => {
                let rows = match &run.data_source {
                    Some(e) => match eval(e, le.scope, le.env)? {
                        Value::Json(j) => j,
                        Value::Null => Arc::new(serde_json::Value::Array(Vec::new())),
                        other => {
                            return Err(Error::eval(format!("crosstab data source is a {}, expected a list", other.type_name())))
                        }
                    },
                    None => Arc::new(serde_json::Value::Array(Vec::new())),
                };
                crate::data::records_from_json(&report, &rows)?
            }
        };
        // Read here rather than by a fill of their own: counted here.
        count_rows(le.images, records.len())?;
        let records = ordered::ordered(le, &mut report, records, &run_params)?;
        // The subdataset's variables, when the crosstab reads them.
        if reads_variables(ct, &settings) {
            run_vars = Some(run_variables(le, &report, &records, run_params.clone())?);
        }
        run_records = records;
        dataset_fields = report.fields.clone();
    }
    let own_records: Vec<Row> = run_records.iter().map(Row::Borrowed).collect();
    let taken = le.records;
    // Rows of the report: those taken in since the crosstab last started over.
    let (records, fields, first): (&[Row], &[Field], usize) = if sub {
        (&own_records, &dataset_fields, 0)
    } else if taken.rows.on {
        let end = taken.rows.vars.len().min(taken.records.len());
        let start = match &settings.reset {
            ResetType::Group(g) => le.report.groups.iter().position(|x| &x.name == g).map_or(0, |i| taken.rows.groups[i]),
            ResetType::Page => taken.rows.page,
            ResetType::Column => taken.rows.column,
            ResetType::Report | ResetType::None => 0,
        };
        let start = start.min(end);
        (&taken.records[start..end], &le.report.fields, start)
    } else {
        (taken.records, &le.report.fields, 0)
    };
    let vars_of = |i: usize| -> Option<(&[Value], &HashMap<String, usize>)> {
        match &run_vars {
            Some((vars, index)) => vars.get(i).map(|v| (&v[..], index)),
            None if !sub && taken.rows.on => taken.rows.vars.get(first + i).map(|v| (&v[..], taken.var_index)),
            None => None,
        }
    };

    let defs: Vec<VarDef> = ct
        .measures
        .iter()
        .map(|m| VarDef {
            name: m.name.clone(),
            class: m.class,
            calculation: m.calculation,
            reset: ResetType::Report,
            increment: ResetType::None,
            expression: m.expr.clone(),
            initial: None,
        })
        .collect();
    let (n, mm) = (ct.row_groups.len(), ct.column_groups.len());
    let mut row_paths = Vec::new();
    let mut column_paths = Vec::new();
    let mut seen_rows = HashSet::new();
    let mut seen_columns = HashSet::new();
    let mut aggregates: HashMap<String, Vec<VarState>> = HashMap::new();
    let mut any = false;
    for (i, record) in records.iter().enumerate() {
        let scope =
            RecordScope { record, fields, params: if sub { Some(&run_params) } else { None }, vars: vars_of(i), outer: le.scope };
        if let Some(w) = settings.increment_when {
            if !condition(&eval(w, &scope, le.env)?, le.env)? {
                continue;
            }
        }
        any = true;
        let bucket = |g: &CrosstabGroup| -> Result<Value> {
            Ok(match &g.bucket {
                Some(e) => g.class.coerce(eval(e, &scope, le.env)?),
                None => Value::Null,
            })
        };
        let row = ct.row_groups.iter().map(bucket).collect::<Result<Vec<_>>>()?;
        let column = ct.column_groups.iter().map(bucket).collect::<Result<Vec<_>>>()?;
        let values = ct
            .measures
            .iter()
            .map(|m| match &m.expr {
                Some(e) => eval(e, &scope, le.env),
                None => Ok(Value::Null),
            })
            .collect::<Result<Vec<_>>>()?;
        if seen_rows.insert(key(&row)) {
            row_paths.push(row.clone());
        }
        if seen_columns.insert(key(&column)) {
            column_paths.push(column.clone());
        }
        for k in 0..=n {
            for l in 0..=mm {
                let cell = format!("{}|{}", key(&row[..k]), key(&column[..l]));
                let states = aggregates.entry(cell).or_insert_with(|| vec![VarState::default(); defs.len()]);
                for (i, v) in values.iter().enumerate() {
                    update_var(&mut states[i], &defs[i], v.clone());
                }
            }
        }
    }
    let totals = |gs: &[CrosstabGroup]| gs.iter().map(|g| g.total_position).collect::<Vec<_>>();
    // `isDataPreSorted`: buckets come in the order of the rows, not sorted (those with an
    // `orderByExpression` still sort by it).
    let pre_sorted = settings.pre_sorted;
    let order =
        |gs: &[CrosstabGroup]| gs.iter().map(|g| g.descending && !(pre_sorted && g.order_by.is_none())).collect::<Vec<_>>();
    let arrival = |paths: &[Vec<Value>], gs: &[CrosstabGroup]| {
        let mut first = HashMap::new();
        if pre_sorted {
            for (i, _) in gs.iter().enumerate().filter(|(_, g)| g.order_by.is_none()) {
                for p in paths {
                    let n = first.len() as i64;
                    first.entry(key(&p[..=i])).or_insert(Value::Long(n));
                }
            }
        }
        first
    };
    let (row_arrival, column_arrival) = (arrival(&row_paths, &ct.row_groups), arrival(&column_paths, &ct.column_groups));
    // Like JasperReports, totals add up the values of the buckets below them in print order
    // (not the rows again), which decides how floating-point sums round.
    {
        use crate::crosstab::{prefixes, sorted_paths};
        let rows_sorted = sorted_paths(&row_paths, &order(&ct.row_groups), &row_arrival);
        let columns_sorted = sorted_paths(&column_paths, &order(&ct.column_groups), &column_arrival);
        let cell = |r: &[Value], c: &[Value]| format!("{}|{}", key(r), key(c));
        let merge_into = |target: String, parts: Vec<String>, aggregates: &mut HashMap<String, Vec<VarState>>| {
            let merged: Vec<Option<VarState>> = (0..defs.len())
                .map(|i| {
                    let states: Vec<&VarState> = parts.iter().filter_map(|p| aggregates.get(p)).map(|s| &s[i]).collect();
                    merge_states(&defs[i], &states)
                })
                .collect();
            if let Some(t) = aggregates.get_mut(&target) {
                for (i, m) in merged.into_iter().enumerate() {
                    if let Some(m) = m {
                        t[i] = m;
                    }
                }
            }
        };
        // Column totals of every detail row, deepest first.
        for r in &rows_sorted {
            for l in (0..mm).rev() {
                for p in prefixes(&columns_sorted, l) {
                    let children: Vec<String> = prefixes(&columns_sorted, l + 1)
                        .into_iter()
                        .filter(|c| key(&c[..l]) == key(&p))
                        .map(|c| cell(r, &c))
                        .collect();
                    merge_into(cell(r, &p), children, &mut aggregates);
                }
            }
        }
        // Then row totals of every column and column total.
        for l in 0..=mm {
            for p in prefixes(&columns_sorted, l) {
                for k in (0..n).rev() {
                    for q in prefixes(&rows_sorted, k) {
                        let children: Vec<String> = prefixes(&rows_sorted, k + 1)
                            .into_iter()
                            .filter(|c| key(&c[..k]) == key(&q))
                            .map(|c| cell(&c, &p))
                            .collect();
                        merge_into(cell(&q, &p), children, &mut aggregates);
                    }
                }
            }
        }
    }
    // A cell without data shows zero for sums and counts, nothing for the rest.
    let empty: Vec<Value> = ct
        .measures
        .iter()
        .map(|m| match m.calculation {
            Calculation::Sum | Calculation::Count | Calculation::DistinctCount => m.class.zero(),
            _ => Value::Null,
        })
        .collect();
    let values: HashMap<String, Vec<Value>> =
        aggregates.into_iter().map(|(k, states)| (k, states.into_iter().map(|s| s.value).collect())).collect();
    let mut filled = Filled {
        crosstab: ct.clone(),
        rows: Vec::new(),
        columns: Vec::new(),
        row_heights: Vec::new(),
        column_widths: Vec::new(),
        values,
        empty,
        params,
        parts: Vec::new(),
    };
    // `orderByExpression`: each bucket's sort value, computed on its totals.
    let mut row_order = row_arrival.clone();
    let mut column_order = column_arrival.clone();
    for (row_axis, groups, paths, arrival) in
        [(true, &ct.row_groups, &row_paths, &row_arrival), (false, &ct.column_groups, &column_paths, &column_arrival)]
    {
        for (i, g) in groups.iter().enumerate() {
            let Some(e) = &g.order_by else { continue };
            let sorted = crate::crosstab::sorted_paths(paths, &order(groups), arrival);
            for prefix in crate::crosstab::prefixes(&sorted, i + 1) {
                let none: &[Value] = &[];
                let (row, column) = if row_axis { (&prefix[..], none) } else { (none, &prefix[..]) };
                let v = eval(e, &CellScope::new(&filled, row, column, le.scope), le.env)?;
                if row_axis {
                    row_order.insert(key(&prefix), v);
                } else {
                    column_order.insert(key(&prefix), v);
                }
            }
        }
    }
    if any {
        filled.rows = leaves(&row_paths, &totals(&ct.row_groups), &order(&ct.row_groups), &row_order);
        filled.columns = leaves(&column_paths, &totals(&ct.column_groups), &order(&ct.column_groups), &column_order);
    }
    let (widths, heights) = sizes(ct);
    filled.column_widths = filled.columns.iter().map(|c| widths[c.level]).collect();
    filled.row_heights = filled.rows.iter().map(|r| heights[r.level]).collect();
    let header_w: f32 = ct.row_groups.iter().map(|g| g.size).sum();
    filled.parts = split_parts(&filled.column_widths, header_w, ct.repeat_row_headers, el.width);
    Ok(Arc::new(filled))
}

/// Whether the buckets, measures or `incrementWhenExpression` of a crosstab read variables.
fn reads_variables(ct: &CrosstabElement, settings: &crate::crosstab::DatasetSettings) -> bool {
    let mut names = Vec::new();
    let groups = ct.row_groups.iter().chain(&ct.column_groups).filter_map(|g| g.bucket.as_ref());
    for e in groups.chain(ct.measures.iter().filter_map(|m| m.expr.as_ref())).chain(settings.increment_when) {
        e.variables(&mut names);
    }
    !names.is_empty()
}

/// The variables of a dataset after each of its rows, and the index of each by name.
type RowVariables = (Vec<Box<[Value]>>, HashMap<String, usize>);

/// The variables of a crosstab's subdataset after each of its rows, by name: the rows run
/// through the subdataset's variables and groups, with nothing printed.
fn run_variables(
    le: &mut LayoutEnv,
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
) -> Result<RowVariables> {
    let env = EvalEnv { locale: le.env.locale, groovy: report.language == Language::Groovy, now: le.env.now };
    // The rows were counted where they were read: going through them again counts nothing.
    let read = le.images.rows_read;
    le.images.rows_read = read.saturating_sub(records.len());
    let mut filler = new_filler(report, Rows::from_slice(records, report), params, le.fonts, le.images, &env)?;
    filler.taken.on = true;
    filler.take_rows()?;
    let taken = (std::mem::take(&mut filler.taken.vars), std::mem::take(&mut filler.var_index));
    drop(filler);
    le.images.rows_read = read;
    le.fonts.set_language(le.env.locale.tag);
    Ok(taken)
}

/// Combines the aggregates of several buckets in order, the way JasperReports computes crosstab
/// totals. `None` for calculations that are kept as computed from the rows.
fn merge_states(def: &VarDef, states: &[&VarState]) -> Option<VarState> {
    let class = def.class;
    let mut out = VarState { initialized: states.iter().any(|s| s.initialized), ..VarState::default() };
    match def.calculation {
        Calculation::Sum => {
            for s in states {
                if let Some(v) = &s.sum {
                    out.sum = Some(match &out.sum {
                        Some(t) => add_values(t, v, class),
                        None => v.clone(),
                    });
                }
            }
            out.value = out.sum.clone().unwrap_or(Value::Null);
        }
        Calculation::Count => {
            out.count = states.iter().map(|s| s.count).sum();
            out.value = class.coerce(Value::Long(out.count));
            if matches!(class, JavaType::Object | JavaType::Number) {
                out.value = Value::Int(out.count as i32);
            }
        }
        Calculation::Average => {
            for s in states {
                out.count += s.count;
                if let Some(v) = &s.sum {
                    out.sum = Some(match &out.sum {
                        Some(t) => add_values(t, v, class),
                        None => v.clone(),
                    });
                }
            }
            out.value = match &out.sum {
                Some(s) if out.count > 0 => average(s, out.count, class),
                _ => Value::Null,
            };
        }
        Calculation::Highest | Calculation::Lowest => {
            let want =
                if def.calculation == Calculation::Highest { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less };
            for s in states {
                if !s.value.is_null() && (out.value.is_null() || s.value.compare(&out.value) == Some(want)) {
                    out.value = s.value.clone();
                }
            }
        }
        // The first bucket in print order that took a row in (`JRFirstIncrementer.combine`).
        Calculation::First => {
            if let Some(s) = states.iter().find(|s| s.initialized) {
                out.value = s.value.clone();
            }
        }
        Calculation::DistinctCount => {
            for s in states {
                out.distinct.extend(s.distinct.iter().cloned());
            }
            out.value = class.coerce(Value::Long(out.distinct.len() as i64));
        }
        _ => return None,
    }
    Some(out)
}

/// Prints the pieces of a crosstab that fit in `room`, at `(x, y)`: one frame per piece with
/// a frame per cell, as JasperReports prints them.
fn render_crosstab(
    le: &mut LayoutEnv,
    at: &crate::crosstab::Rest,
    room: f32,
    el: &Element,
    x: f32,
    y: f32,
    out: &mut Vec<Laid>,
) -> Result<()> {
    let f = &*at.filled;
    let (chunks, _, _) = f.plan(at.part, at.row, room);
    let mut outer = el.clone();
    outer.mode = Mode::Transparent;
    outer.tag = outer.tag.or(Some(Tag::Table));
    let none: &[Value] = &[];
    let (row_counts, column_counts) = (f.detail_counts(true), f.detail_counts(false));
    for ch in chunks {
        let top = y + ch.y;
        let hh = if ch.with_headers { f.header_height() } else { 0.0 };
        let rows_h: f32 = ch.rows.clone().map(|r| f.row_heights[r]).sum();
        let hw = f.headers_width(ch.part);
        let mark = open_mark(out, &outer, Shape::Frame, None, x, top, f.part_width(ch.part), hh + rows_h);
        if ch.with_headers {
            if let (Some(c), true) = (&f.crosstab.header_cell, hw > 0.0 && hh > 0.0) {
                place_cell(le, c, [x, top, hw, hh], (0.0, 0.0), &CellScope::new(f, none, none, le.scope), out, Tag::HeaderCell)?;
            }
            for (first, hc) in f.column_headers_from(ch.part) {
                let Some(c) = hc.contents else { continue };
                let g = &f.crosstab.column_groups[hc.group];
                let dx = if hc.total { 0.0 } else { header_offset(g.header_position, hc.w, f.design_width(hc.group)) };
                let scope =
                    CellScope { counts: (None, Some(column_counts[first])), ..CellScope::new(f, none, &hc.values, le.scope) };
                place_cell(le, c, [x + hc.x, top + hc.y, hc.w, hc.h], (dx, 0.0), &scope, out, Tag::HeaderCell)?;
            }
        }
        let mut ry = top + hh;
        for r in ch.rows.clone() {
            let row = &f.rows[r];
            if hw > 0.0 {
                for hc in f.row_headers(r, &ch.rows, ry) {
                    let Some(c) = hc.contents else { continue };
                    let g = &f.crosstab.row_groups[hc.group];
                    let dy = if hc.total { 0.0 } else { header_offset(g.header_position, hc.h, f.design_height(hc.group)) };
                    let scope =
                        CellScope { counts: (Some(row_counts[r]), None), ..CellScope::new(f, &hc.values, none, le.scope) };
                    place_cell(le, c, [x + hc.x, hc.y, hc.w, hc.h], (0.0, dy), &scope, out, Tag::RowHeaderCell)?;
                }
            }
            let mut cx = x + hw;
            for c in f.parts[ch.part].clone() {
                let column = &f.columns[c];
                let w = f.column_widths[c];
                if let Some(contents) = f.cell_contents(row, column) {
                    let scope = CellScope {
                        counts: (Some(row_counts[r]), Some(column_counts[c])),
                        ..CellScope::new(f, &row.values, &column.values, le.scope)
                    };
                    place_cell(le, contents, [cx, ry, w, f.row_heights[r]], (0.0, 0.0), &scope, out, Tag::DataCell)?;
                }
                cx += w;
            }
            ry += f.row_heights[r];
        }
        close_mark(out, mark);
    }
    Ok(())
}

/// How far a group header's contents move inside the cells they span (`headerPosition`).
fn header_offset(position: HeaderPosition, span: f32, extent: f32) -> f32 {
    match position {
        HeaderPosition::Middle => ((span - extent) / 2.0).max(0.0).floor(),
        HeaderPosition::End => (span - extent).max(0.0),
        _ => 0.0,
    }
}

/// Lays out a cell's contents frame at `[x, y, w, h]`, its elements moved by `shift`.
#[allow(clippy::too_many_arguments)]
fn place_cell(
    le: &mut LayoutEnv,
    contents: &Element,
    [x, y, w, h]: [f32; 4],
    shift: (f32, f32),
    scope: &dyn Scope,
    out: &mut Vec<Laid>,
    tag: Tag,
) -> Result<()> {
    let mut frame = contents.clone();
    frame.tag = frame.tag.or(Some(tag));
    frame.x = x;
    frame.y = y;
    frame.width = w;
    frame.height = h;
    if let ElementKind::Frame { children, .. } = &mut frame.kind {
        for c in children.iter_mut() {
            c.x += shift.0;
            c.y += shift.1;
        }
    }
    let mut cell_le = LayoutEnv {
        fonts: &mut *le.fonts,
        frame_styles: &mut *le.frame_styles,
        images: &mut *le.images,
        repeated: le.repeated,
        first_on_page: le.first_on_page,
        changed_groups: le.changed_groups,
        env: le.env,
        scope,
        charts: le.charts,
        report: le.report,
        records: le.records,
        min_height: 0.0,
        split_tall: le.split_tall,
        fixed: le.fixed,
        measure: le.measure,
        breaks: Breaks::default(),
    };
    let layout = layout_elements(&mut cell_le, std::slice::from_ref(&frame), y + h, None)?;
    out.extend(layout.items);
    Ok(())
}

/// Fills a table component: the report Jasper builds from the printed columns, run like a
/// subreport over the rows of the table's data source.
/// Returns its content, the width of its printed columns and whether it has a break that did not
/// apply where it is printed.
fn run_table(le: &mut LayoutEnv, t: &TableElement, width: f32) -> Result<(Shared, f32, bool)> {
    let (scope, env) = (le.scope, le.env);
    let columns = crate::table::fill_columns(&t.columns, &mut |e| Ok(matches!(eval(e, scope, env)?, Value::Bool(true))))?;
    if columns.is_empty() {
        return Ok((Default::default(), 0.0, false));
    }
    let columns_width = columns.iter().map(|c| c.width).sum();
    let report = crate::table::report(t, &columns, width);
    let (content, broken) = run_dataset_report(le, &t.run, report, "table", true)?;
    Ok((content, columns_width, broken))
}

/// Fills a report built for a table or list over the rows of its dataset run. `paged`: its
/// page and column variables start again at the page and column breaks of the report it is in,
/// as in a table, which JasperReports fills as a subreport (a list's run on over them).
fn run_dataset_report(le: &mut LayoutEnv, run: &DatasetRun, report: Report, what: &str, paged: bool) -> Result<(Shared, bool)> {
    if le.images.depth >= MAX_SUBREPORT_DEPTH {
        return Err(Error::Unsupported(format!("{what}: nested more than {MAX_SUBREPORT_DEPTH} levels")));
    }
    let (params, records) = run_inputs(run, &report, le.scope, le.env, what, le.images)?;
    let env = EvalEnv { locale: le.env.locale, groovy: report.language == Language::Groovy, now: le.env.now };
    count_run(le, what)?;
    if paged && le.breaks.on && turns_pages(&report) {
        return Ok((fill_by_page(le, Arc::new(report), records, params)?.0, false));
    }
    let kept = paged.then(|| params.clone());
    le.images.depth += 1;
    let filled = fill_flow(&report, &records, params, le.fonts, le.images, &env, paged);
    le.images.depth -= 1;
    let Flowed { segments, delayed, broken, .. } = filled?;
    if broken && paged && le.breaks.on {
        return Ok((fill_by_page(le, Arc::new(report), records, kept.unwrap_or_default())?.0, false));
    }
    let first_cut = !refills(&report);
    let delayed = if first_cut { Delayed::default() } else { delayed };
    let source = kept.map(|params| Refill {
        report: Arc::new(report),
        records,
        params,
        locale: le.env.locale.clone(),
        now: le.env.now,
        alone: true,
        summary_only: false,
        first_cut,
    });
    Ok((content(le.images, segments, source, delayed), broken && paged))
}

/// Filled content as elements hold it.
type Shared = Arc<Vec<Segment>>;

/// What is left of filled content cut on a page: the segments `heads` of `all` (its page and
/// column headers, printed again), then `all[from..]`. It is kept in place in what was filled,
/// not copied for each page, and read only as far as a page needs, so that content over many
/// pages costs each page about what it prints; an element holds it as an empty stand-in (see
/// [`keep_rest`]).
#[derive(Debug, Clone)]
pub(crate) struct ContentRest {
    all: Shared,
    heads: Vec<usize>,
    from: usize,
    /// Worked out once for `all`, shared by what is left of it page after page.
    index: Arc<std::sync::OnceLock<ContentIndex>>,
}

/// What [`ContentRest`] looks up in all of the content.
#[derive(Debug)]
struct ContentIndex {
    /// Where the page and column headers are (`header` segments but the page footers).
    headers: Vec<usize>,
    /// Where the last page footer is.
    last_footer: Option<usize>,
    /// The heights of the bands (the segments but the page footers) before each segment, when
    /// any sum of them comes out the same in whatever order it is added: every height a
    /// multiple of the same power of two, and twice all of them together still exact. A
    /// height is then worked out from these without adding the bands up again, and is the
    /// same to the bit as [`flow_height`].
    before: Option<Vec<f32>>,
}

impl ContentIndex {
    fn of(all: &[Segment]) -> ContentIndex {
        let headers = all.iter().enumerate().filter(|(_, s)| s.header && !s.footer).map(|(i, _)| i).collect();
        let last_footer = all.iter().rposition(|s| s.footer && !s.header);
        ContentIndex { headers, last_footer, before: exact_sums(all) }
    }
}

/// The heights of the bands of `all` before each of its segments, when every sum of them is
/// exact (see [`ContentIndex::before`]).
fn exact_sums(all: &[Segment]) -> Option<Vec<f32>> {
    // The finest power of two the heights are multiples of (up to 2^-16).
    let mut unit = 1.0f32;
    for s in all.iter().filter(|s| !s.footer) {
        if !(s.height.is_finite() && s.height >= 0.0) {
            return None;
        }
        while (s.height * unit).fract() != 0.0 {
            unit *= 2.0;
            if unit > 65536.0 {
                return None;
            }
        }
    }
    // Every partial sum, of a part of the content with its headers again, is a multiple of
    // 1/unit below 2^24/unit: exact in f32.
    let total: f64 = all.iter().filter(|s| !s.footer).map(|s| f64::from(s.height)).sum();
    if 2.0 * total * f64::from(unit) >= f64::from(1u32 << 24) {
        return None;
    }
    let mut before = Vec::with_capacity(all.len() + 1);
    let mut sum = 0.0f32;
    for s in all {
        before.push(sum);
        if !s.footer {
            sum += s.height;
        }
    }
    before.push(sum);
    Some(before)
}

impl ContentRest {
    /// All of `content`.
    fn whole(content: Shared) -> ContentRest {
        ContentRest { all: content, heads: Vec::new(), from: 0, index: Default::default() }
    }

    fn index(&self) -> &ContentIndex {
        self.index.get_or_init(|| ContentIndex::of(&self.all))
    }

    fn iter(&self) -> impl Iterator<Item = &Segment> + Clone {
        self.heads.iter().map(|&i| &self.all[i]).chain(self.all[self.from..].iter())
    }

    /// The bands (the segments but the page footers), each with the page footer for a page
    /// that ends before it: the last one given before it (see `Filler::flow_footer`).
    fn bands(&self) -> impl Iterator<Item = (&Segment, Option<&Segment>)> {
        let mut footer = None;
        self.iter().filter_map(move |s| {
            if s.footer {
                // A page-start mark (see `Filler::flow_page_start`) is no page footer.
                if !s.header {
                    footer = Some(s);
                }
                None
            } else {
                Some((s, footer))
            }
        })
    }

    /// As [`ContentRest::bands`], where each band and its page footer are in all of the content.
    fn band_indexes(&self) -> impl Iterator<Item = (usize, Option<usize>)> + '_ {
        let mut footer = None;
        self.heads.iter().copied().chain(self.from..self.all.len()).filter_map(move |i| {
            if self.all[i].footer {
                if !self.all[i].header {
                    footer = Some(i);
                }
                None
            } else {
                Some((i, footer))
            }
        })
    }

    /// The last page footer given in the content.
    fn last_footer(&self) -> Option<&Segment> {
        self.last_footer_index().map(|i| &self.all[i])
    }

    /// Where the last page footer given in the content is in all of it.
    fn last_footer_index(&self) -> Option<usize> {
        // The headers printed again are no page footers.
        self.index().last_footer.filter(|&i| i >= self.from)
    }

    /// The content's height, leaving out page-footer templates: [`flow_height`], without adding
    /// up all of it where that gives the same.
    fn height(&self) -> f32 {
        if let Some(before) = &self.index().before {
            let heads = flow_height(self.heads.iter().map(|&i| &self.all[i]));
            let height = heads + (before[self.all.len()] - before[self.from]);
            // A sum of nothing may be -0.0.
            if height != 0.0 {
                return height;
            }
        }
        flow_height(self.iter())
    }

    /// What goes on after the content is cut before its band `k` (counting the segments but
    /// the page footers): its page and column headers, printed again, then the bands after the
    /// cut and the page footers given among them. `None` when the content has no band `k`.
    fn after(&self, k: usize) -> Option<ContentRest> {
        let last = self.iter().enumerate().filter(|(_, s)| !s.footer).map(|(i, _)| i).nth(k.checked_sub(1)?)?;
        let n = self.heads.len();
        let headers = &self.index().headers;
        let later = headers.partition_point(|&i| i < self.from);
        let mut heads: Vec<usize> = self.heads.iter().copied().filter(|&i| self.all[i].header && !self.all[i].footer).collect();
        heads.extend_from_slice(&headers[later..]);
        let from = if last < n {
            heads.extend_from_slice(&self.heads[last + 1..]);
            self.from
        } else {
            self.from + (last - n) + 1
        };
        // Cut where a page of the summary alone starts: no headers printed again on it.
        if last >= n && self.all[from..].iter().take_while(|s| s.footer).any(|s| s.header) {
            heads.clear();
        }
        Some(ContentRest { all: self.all.clone(), heads, from, index: self.index.clone() })
    }
}

impl ContentRest {
    /// Whether the content cut before its band `k` goes on with a page of the summary alone
    /// (a page-start mark comes right before that band, see `Filler::flow_page_start`).
    fn bare_before(&self, k: usize) -> bool {
        let mut bands = 0;
        let mut bare = false;
        for s in self.iter() {
            if s.footer {
                bare |= s.header;
                continue;
            }
            if bands == k {
                return bare;
            }
            bands += 1;
            bare = false;
        }
        false
    }
}

/// Height of content, leaving out page-footer templates (as [`Segment::flow_height`]).
fn flow_height<'s>(segments: impl Iterator<Item = &'s Segment>) -> f32 {
    segments.filter(|s| !s.footer).map(|s| s.height).sum()
}

/// The stand-in an element holds for `rest`, which it stands for while it is in use.
fn keep_rest(images: &mut ImageStore, rest: ContentRest) -> Shared {
    let stand_in = Shared::default();
    images.rests.retain(|(kept, _)| kept.strong_count() > 0);
    images.rests.push((Arc::downgrade(&stand_in), rest));
    stand_in
}

/// The content an element holds: what its stand-in stands for (see [`keep_rest`]), or else
/// all of it.
fn rest_of(images: &mut ImageStore, content: &Shared) -> ContentRest {
    if !images.rests.is_empty() {
        images.rests.retain(|(kept, _)| kept.strong_count() > 0);
        if let Some((_, rest)) = images.rests.iter().find(|(kept, _)| std::ptr::eq(kept.as_ptr(), Arc::as_ptr(content))) {
            return rest.clone();
        }
    }
    ContentRest::whole(content.clone())
}

/// A report filled without pagination.
struct Flowed {
    /// Its bands.
    segments: Vec<Segment>,
    /// Its final variables.
    vars: HashMap<String, Value>,
    /// The page breaks it foresaw (see [`FlowBreaks`]).
    foreseen: Vec<usize>,
    /// Its values evaluated later.
    delayed: Delayed,
    /// It has a `<break>`, which did nothing.
    broken: bool,
}

/// Whether a subreport or table has variables that start again with each page or column, or
/// texts or charts evaluated when the page or column ends, so that it is filled again where
/// the report it is in breaks the page (see [`Refill`]).
fn refills(report: &Report) -> bool {
    !report.horizontal
        && (report.variables.iter().any(|v| matches!(v.reset, ResetType::Page | ResetType::Column)) || waits_for_pages(report))
}

/// Whether a subreport's summary prints differently on a page of its own than under its last
/// rows (see `Filler::flow_summary_alone`): without the page and column headers before it and
/// the column and page footers after it. Such a subreport is filled again for that page where
/// the report it is in breaks the page right before its summary.
fn summary_alone_differs(report: &Report) -> bool {
    !report.horizontal
        && report.last_page_footer.is_none()
        && report.summary.is_some()
        && [&report.page_header, &report.column_header, &report.column_footer, &report.page_footer].iter().any(|b| b.is_some())
}

/// Whether a report has texts or charts evaluated when the page or column ends outside its
/// page footers, which are laid out where each page ends (see `Filler::flow_footer`).
fn waits_for_pages(report: &Report) -> bool {
    fn waits(elements: &[Element]) -> bool {
        elements.iter().any(|e| match &e.kind {
            ElementKind::Text(TextElement { content: TextContent::Expression { evaluation_time, .. }, .. }) => {
                matches!(evaluation_time, EvaluationTime::Page | EvaluationTime::Column)
            }
            ElementKind::Chart(ch) => matches!(ch.evaluation_time, EvaluationTime::Page | EvaluationTime::Column),
            ElementKind::Frame { children, .. } => waits(children),
            _ => false,
        })
    }
    let r = report;
    let groups = r.groups.iter().flat_map(|g| g.header.iter().chain(&g.footer));
    [&r.title, &r.page_header, &r.column_header, &r.column_footer, &r.summary, &r.no_data]
        .into_iter()
        .flatten()
        .chain(&r.detail)
        .chain(groups)
        .any(|b| waits(&b.elements))
}

/// What a subreport or table was filled from, kept to fill it again with its page and column
/// variables starting over where the report it is in breaks the page. JasperReports fills it a
/// page at a time as the master breaks; ferroreport fills it whole before the breaks are known,
/// then cuts it: where a cut was not foreseen, what follows is filled again.
#[derive(Debug)]
pub(crate) struct Refill {
    report: Arc<Report>,
    records: Vec<Record>,
    params: HashMap<String, Value>,
    locale: crate::format::Locale,
    now: chrono::NaiveDateTime,
    /// A subreport's: its summary takes a page of its own where the page breaks right before
    /// it (see [`FlowBreaks::alone`]).
    alone: bool,
    /// Filled again only where it is cut right before its summary: it has no page or column
    /// variables, and only its summary's page changes with where the page breaks (see
    /// [`summary_alone_differs`]).
    summary_only: bool,
    /// Kept only for its first cut (see [`first_page_alone`]): where else it is cut changes
    /// nothing in it.
    first_cut: bool,
}

/// Filled content that is filled again where it is cut (see [`Refill`]). `confirmed`: the cuts
/// made so far; `foreseen`: the page breaks the fill foresaw after them, for pages with `room`
/// points for the content (see [`FlowBreaks`]); all as indexes of the bands (the segments
/// but the page footers) the pages start with. The content is either all of it (`base` 0,
/// `headers` 0) or what goes on after the cut at `base`: `headers` page and column header
/// bands printed again, then the bands from index `base` on.
#[derive(Debug, Clone)]
pub(crate) struct Refillable {
    source: Arc<Refill>,
    confirmed: Vec<usize>,
    foreseen: Vec<usize>,
    room: Option<f32>,
    base: usize,
    headers: usize,
    /// The values evaluated later in the fill the content is cut from.
    delayed: Arc<Delayed>,
    /// What the parts printed before the content's last page wait for.
    settle: Arc<Settle>,
}

/// The texts and charts of filled content evaluated after their band (`evaluationTime` other
/// than Now and Band), with the values they had when it was filled: each as the index of its
/// segment and its own index there, in order.
#[derive(Debug, Default)]
pub(crate) struct Delayed {
    items: Vec<(usize, usize)>,
    /// For each segment when there are any: the bands (the segments but the page footers)
    /// before it, which number it the same in every fill of the content (see [`Refillable`]).
    bands: Vec<usize>,
}

impl Delayed {
    /// The delayed items of segment `seg`.
    fn of(&self, seg: usize) -> impl Iterator<Item = usize> + '_ {
        let from = self.items.partition_point(|&(s, _)| s < seg);
        self.items[from..].iter().take_while(move |&&(s, _)| s == seg).map(|&(_, i)| i)
    }

    /// The key of a delayed item of segment `seg`: its band, or, in the page footer printed
    /// where the page ends before band `cut`, that band.
    fn key(&self, seg: usize, item: usize, cut: Option<usize>) -> DelayedKey {
        DelayedKey { band: cut.unwrap_or(self.bands[seg]), footer: cut.is_some(), item }
    }
}

/// Where a delayed item is in every fill of refilled content: in band `band`, or in the page
/// footer for a page that ends before it; and its index there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct DelayedKey {
    band: usize,
    footer: bool,
    item: usize,
}

/// Refilled content split over pages takes each page's part from a fill that knows the breaks
/// before it, not those after: its values evaluated later (`evaluationTime` Report, Page,
/// Column, Group or Auto) are known only when the content ends, from the fill its last page
/// is cut from, which makes every break. JasperReports, which fills it a page at a time,
/// evaluates them on the pages it printed when their moment comes in the subreport's own filler
/// (JRBaseFiller.resolvePageBoundElements at its page breaks, resolveGroupBoundElements,
/// resolveReportBoundElements when it ends).
#[derive(Debug, Default)]
pub(crate) struct Settle {
    /// A part printed before the last page waits.
    waiting: std::sync::atomic::AtomicBool,
    last: std::sync::OnceLock<LastFill>,
}

/// The fill the last page of refilled content was cut from, with where its delayed items are.
#[derive(Debug)]
struct LastFill {
    all: Shared,
    at: HashMap<DelayedKey, (usize, usize)>,
}

impl Settle {
    fn wait(&self) {
        self.waiting.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn waits(&self) -> bool {
        self.waiting.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn settled(&self) -> bool {
        self.last.get().is_some()
    }

    /// The content ended: `all` is the fill its last page was cut from.
    fn settle(&self, all: &Shared, delayed: &Delayed) {
        self.last.get_or_init(|| {
            let mut at = HashMap::with_capacity(delayed.items.len());
            for &(seg, item) in &delayed.items {
                let footer = all[seg].footer;
                // The page footer for a page that ends before a band is the last one given
                // before it (see `ContentRest::bands`).
                at.insert(DelayedKey { band: delayed.bands[seg], footer, item }, (seg, item));
            }
            LastFill { all: all.clone(), at }
        });
    }

    /// What the item `key` prints in the fill the content ended with.
    fn item(&self, key: DelayedKey) -> Option<PrintItem> {
        let last = self.last.get()?;
        let &(seg, item) = last.at.get(&key)?;
        last.all[seg].items.get(item).cloned()
    }
}

/// The values evaluated later of a part of refilled content (see [`Settle`]), as the segment
/// of the part, the item there, and its key.
type Waiting = (Arc<Settle>, Vec<(usize, usize, DelayedKey)>);

/// Refilled content that ended: the fill its last page was cut from, with its values
/// evaluated later (see [`Settle::settle`]).
type Settled = (Arc<Settle>, Shared, Arc<Delayed>);

/// A delayed item of refilled content printed on a page before its last: what it printed
/// then, used when the content does not end (see [`Settle`]).
#[derive(Debug, Clone)]
struct FromLastFill {
    settle: Arc<Settle>,
    key: DelayedKey,
    printed: PrintItem,
    /// Where the box it is drawn in is in its segment (the box is the deferred text's own).
    at: (f32, f32),
}

/// Where the report a subreport or table is in breaks the page, for [`fill_flow_at`]:
/// before the bands `at` (as [`Refillable`] counts them), then, with `room`, wherever the page
/// the content goes on would be full, as the content is cut when it is placed: its page and
/// column headers, the bands that fit, and room left for its page footer.
#[derive(Default)]
struct FlowBreaks<'b> {
    at: &'b [usize],
    room: Option<f32>,
    /// A subreport's content: its summary takes a page of its own where the page breaks right
    /// before it (see `Filler::flow_summary_alone`).
    alone: bool,
}

/// The content an element holds, kept with what it was filled from when it is filled again
/// where it is cut.
fn content(images: &mut ImageStore, segments: Vec<Segment>, source: Option<Refill>, delayed: Delayed) -> Arc<Vec<Segment>> {
    let content = Arc::new(segments);
    if let Some(source) = source {
        let refill = Refillable {
            source: Arc::new(source),
            confirmed: Vec::new(),
            foreseen: Vec::new(),
            room: None,
            base: 0,
            headers: 0,
            delayed: Arc::new(delayed),
            settle: Arc::default(),
        };
        keep_refill(images, &content, refill);
    }
    content
}

/// Remembers how `content` is filled again, for as long as it is in use.
fn keep_refill(images: &mut ImageStore, content: &Arc<Vec<Segment>>, refill: Refillable) {
    images.refills.retain(|(kept, _)| kept.strong_count() > 0);
    images.refills.push((Arc::downgrade(content), refill));
}

/// How `content` is filled again, when it is.
fn find_refill(images: &mut ImageStore, content: &Arc<Vec<Segment>>) -> Option<Refillable> {
    if images.refills.is_empty() {
        return None;
    }
    images.refills.retain(|(kept, _)| kept.strong_count() > 0);
    images.refills.iter().find(|(kept, _)| std::ptr::eq(kept.as_ptr(), Arc::as_ptr(content))).map(|(_, r)| r.clone())
}

/// Fills refilled content again from the start, with page breaks before the bands `at` and,
/// with `room`, those it foresees after them. Its rows were counted when it was first filled.
fn refill(le: &mut LayoutEnv, source: &Refill, at: &[usize], room: Option<f32>) -> Result<Refilled> {
    let env = EvalEnv { locale: &source.locale, groovy: source.report.language == Language::Groovy, now: source.now };
    count_run(le, &source.report.name)?;
    let read = le.images.rows_read;
    le.images.depth += 1;
    let filled = fill_flow_at(
        &source.report,
        &source.records,
        source.params.clone(),
        le.fonts,
        le.images,
        &env,
        &FlowBreaks { at, room, alone: source.alone },
    );
    le.images.depth -= 1;
    le.images.rows_read = read;
    let filled = filled?;
    Ok((filled.segments, filled.foreseen, Arc::new(filled.delayed)))
}

/// Content filled again: its segments, the page breaks it foresaw and its values evaluated
/// later.
type Refilled = (Vec<Segment>, Vec<usize>, Arc<Delayed>);

/// Refilled content, all of it (`base` 0) or the rest of it after the cut at `base`, kept for
/// an element to hold. `None` when the content has no band `base`.
fn refilled_from(images: &mut ImageStore, full: Vec<Segment>, base: usize) -> Option<Shared> {
    let full = Arc::new(full);
    if base == 0 {
        return Some(full);
    }
    Some(keep_rest(images, ContentRest::whole(full).after(base)?))
}

/// The rest of refilled content as it goes on a page: when it is short enough for a page to
/// hold whole, without the page breaks foreseen in it, which a page with more room than
/// foreseen does not make (it prints it whole, and is not cut).
fn last_rest(le: &mut LayoutEnv, content: &Shared) -> Result<Shared> {
    if let Some(paged) = find_paged(le.images, content) {
        // Content filled a page at a time, for pages with less room than this one may have: when
        // it could go on one page, filled again as if it all did, then cut where it does not.
        let rest = rest_of(le.images, content);
        if paged.then.is_none() || rest.iter().nth(1).is_none() || rest.height() > le.report.page_height {
            return Ok(content.clone());
        }
        return refill_paged(le, &paged, None, None);
    }
    let Some(r) = find_refill(le.images, content) else { return Ok(content.clone()) };
    if r.foreseen.is_empty() || rest_of(le.images, content).height() > le.report.page_height {
        return Ok(content.clone());
    }
    let (full, _, delayed) = refill(le, &r.source, &r.confirmed, None)?;
    let Some(rest) = refilled_from(le.images, full, r.base) else { return Ok(content.clone()) };
    keep_refill(le.images, &rest, Refillable { foreseen: Vec::new(), room: None, delayed, ..r });
    Ok(rest)
}

/// Where content is cut to fit `room`: the number of its bands (counting the segments but the
/// page footers) that go on this page. When the content goes on past the page, its page
/// footer prints on this page too, so room is left for it.
fn cut_index(all: &ContentRest, room: f32) -> usize {
    // The page footer for a page that ends before band k + 1: the last one given before it,
    // else the last one of all (see `Filler::flow_footer`).
    let last_footer = all.last_footer();
    let fits_whole = all.height() <= room + 1e-3;
    let mut bands = all.bands().peekable();
    let mut used = 0.0;
    let mut k = 0;
    while let Some((s, own)) = bands.next() {
        let next = bands.peek().and_then(|&(_, f)| f);
        let footer_h = match (next, own) {
            // The last column footers of a table, before its footer: room for the page footer is
            // left under them too, as under any band of the body.
            (Some(next), Some(own)) if next.height == 0.0 && own.height > 0.0 => own.height,
            _ if fits_whole => 0.0,
            _ => next.or(last_footer).map_or(0.0, |f| f.height),
        };
        if used + s.height + footer_h > room + 1e-3 {
            break;
        }
        used += s.height;
        k += 1;
    }
    k
}

/// Whether content that starts with `room` points has to be filled again a page at a time (see
/// [`fill_paged`]): where the first page ends before its first row, among or right after its
/// page and column headers, JasperReports prints there the headers that fit and the footers, and
/// goes on on the next page; and a report that numbers its pages, or counts the rows on them,
/// does so page by page.
fn first_page_alone(content: &ContentRest, room: f32, report: &Report) -> bool {
    if content.height() <= room + 1e-3 {
        return false;
    }
    let k = cut_index(content, room);
    let mut bands = content.bands().map(|(s, _)| s.header).skip(k.saturating_sub(1));
    let before = if k == 0 { Some(true) } else { bands.next() };
    let Some(next) = bands.next() else { return false };
    let framed = report.page_header.is_some()
        || report.column_header.is_some()
        || report.column_footer.is_some()
        || report.page_footer.is_some();
    (framed && (next || before == Some(true))) || counts_pages(report)
}

/// Whether a report prints its page number or how many rows a page or column has.
fn counts_pages(report: &Report) -> bool {
    let read = format!("{report:?}");
    ["PAGE_NUMBER", "PAGE_COUNT", "COLUMN_COUNT"].iter().any(|v| read.contains(&format!("Var(\"{v}\")")))
}

/// Cuts content to fit `room`, filling refilled content again where needed so that its page
/// and column variables start over where it is cut: the content this page takes its part
/// from, the number of its bands that fit (as [`cut_index`]), and, when the content goes on
/// and was refilled, the rest for the next page.
///
/// A cut the last fill foresaw needs no new fill. One it did not foresee fills the content
/// again with the cut made, foreseeing the breaks after it for pages with as much room as this
/// one (the first page's room is no guide to the next ones: none foreseen then). A foreseen
/// break before the cut (this page has more room than foreseen) means this page's part is
/// wrong: it is filled again for this page's room, then without foreseeing.
fn settle_cut(le: &mut LayoutEnv, mut all: Shared, room: f32) -> Result<(Shared, usize, Option<Shared>)> {
    if let Some(paged) = find_paged(le.images, &all) {
        return paged_cut(le, all, paged, room);
    }
    let Some(mut refill_of) = find_refill(le.images, &all) else {
        let k = cut_index(&rest_of(le.images, &all), room);
        return Ok((all, k, None));
    };
    if refill_of.base == 0
        && refill_of.confirmed.is_empty()
        && first_page_alone(&rest_of(le.images, &all), room, &refill_of.source.report)
    {
        let Refillable { source, .. } = refill_of;
        let paged = Paged { source, rooms: Vec::new(), then: None, breaks: le.breaks, heights: Arc::default() };
        return paged_cut(le, all, paged, room);
    }
    if refill_of.source.first_cut {
        let k = cut_index(&rest_of(le.images, &all), room);
        return Ok((all, k, None));
    }
    let mut tries = 0;
    loop {
        let content = rest_of(le.images, &all);
        let k = cut_index(&content, room);
        // Whether the content goes on after the bands that fit.
        let mut bands = content.bands().map(|(s, _)| s);
        let only_headers = bands.by_ref().take(k).filter(|s| !s.header).count() == 0;
        let more = bands.next().is_some();
        if k == 0 || (more && only_headers) {
            // Nothing goes on this page: the content moves whole.
            return Ok((all, k, None));
        }
        let r = refill_of;
        let Some(g) = (r.base + k).checked_sub(r.headers) else { return Ok((all, k, None)) };
        let wrong = r.foreseen.iter().any(|&b| b > r.base && (!more || b < g));
        if wrong {
            if tries == 2 {
                return Ok((all, k, None));
            }
            let room_now = (tries == 0).then_some(room);
            tries += 1;
            let (full, foreseen, delayed) = refill(le, &r.source, &r.confirmed, room_now)?;
            let Some(again) = refilled_from(le.images, full, r.base) else { return Ok((all, k, None)) };
            all = again;
            refill_of = Refillable { foreseen, room: room_now, delayed, ..r };
            keep_refill(le.images, &all, refill_of.clone());
            continue;
        }
        if !more {
            return Ok((all, k, None));
        }
        // It goes on on the next page, with its page and column variables starting over.
        let mut confirmed = r.confirmed.clone();
        confirmed.push(g);
        let (rest, foreseen, room_next, delayed) = if r.foreseen.first() == Some(&g) {
            (content.after(k), r.foreseen[1..].to_vec(), r.room, r.delayed.clone())
        } else if r.source.summary_only && !content.bare_before(k) {
            // Only the page the summary starts changes with where the page breaks.
            (content.after(k), r.foreseen.clone(), r.room, r.delayed.clone())
        } else {
            let room_next = (!r.confirmed.is_empty()).then_some(room);
            let (full, foreseen, delayed) = refill(le, &r.source, &confirmed, room_next)?;
            (ContentRest::whole(Arc::new(full)).after(g), foreseen, room_next, delayed)
        };
        let Some(rest) = rest else { return Ok((all, k, None)) };
        let headers = rest.iter().take_while(|s| s.header && !s.footer).count();
        let rest = keep_rest(le.images, rest);
        let next = Refillable {
            source: r.source.clone(),
            confirmed,
            foreseen,
            room: room_next,
            base: g,
            headers,
            delayed,
            settle: r.settle.clone(),
        };
        keep_refill(le.images, &rest, next);
        return Ok((all, k, Some(rest)));
    }
}

/// The parameters and rows of a dataset run, evaluated where the run is.
fn run_inputs(
    run: &DatasetRun,
    report: &Report,
    scope: &dyn Scope,
    env: &EvalEnv,
    what: &str,
    images: &ImageStore,
) -> Result<(HashMap<String, Value>, Vec<Record>)> {
    let mut params = HashMap::new();
    if let Some(e) = &run.parameters_map {
        if let Value::Json(map) = eval(e, scope, env)? {
            if let Some(obj) = map.as_object() {
                for (k, v) in obj {
                    let class = report.parameters.iter().find(|p| &p.name == k).map(|p| p.class).unwrap_or(JavaType::Object);
                    params.insert(k.clone(), crate::data::json_to_value(v, class)?);
                }
            }
        }
    }
    for (name, e) in &run.parameters {
        params.insert(name.clone(), eval(e, scope, env)?);
    }
    params.entry("REPORT_LOCALE".into()).or_insert_with(|| scope.param("REPORT_LOCALE").unwrap_or_default());
    params.entry("REPORT_TIME_ZONE".into()).or_insert_with(|| scope.param("REPORT_TIME_ZONE").unwrap_or_default());
    inherit_hyphenation(&mut params, report, scope);
    if let Ok(bundle) = scope.param(crate::expr::eval::RESOURCE_BUNDLE) {
        params.entry(crate::expr::eval::RESOURCE_BUNDLE.into()).or_insert(bundle);
    }
    if let (None, true, Some(conn), Some(_)) = (&run.data_source, run.connection, &images.connection, &report.query) {
        let records = query_records(report, &params, conn, env, rows_left(images))?;
        return Ok((params, records));
    }
    let rows = match &run.data_source {
        Some(e) => match eval(e, scope, env)? {
            Value::Json(j) => j,
            Value::Null => Arc::new(serde_json::Value::Array(Vec::new())),
            other => return Err(Error::eval(format!("{what} data source is a {}, expected a list", other.type_name()))),
        },
        None => Arc::new(serde_json::Value::Array(Vec::new())),
    };
    let records = crate::data::records_from_json(report, &rows)?;
    Ok((params, records))
}

fn report_env<'a>(report: &Report, params: &mut HashMap<String, Value>, env: &EvalEnv<'a>) -> EvalEnv<'a> {
    let locale = match params.get("REPORT_LOCALE") {
        Some(Value::Str(tag)) => crate::format::Locale::from_tag(tag),
        Some(_) => env.locale,
        None => {
            let tag = crate::format::locale::report_default(report);
            params.insert("REPORT_LOCALE".into(), Value::str(tag.unwrap_or(env.locale.tag)));
            tag.map(crate::format::Locale::from_tag).unwrap_or(env.locale)
        }
    };
    EvalEnv { locale, ..*env }
}

/// The time zone `REPORT_TIME_ZONE` names: an ID such as `America/Santo_Domingo` (UTC when
/// null, as when it is not given).
fn time_zone(params: &HashMap<String, Value>) -> Result<crate::format::zone::TimeZone> {
    match params.get("REPORT_TIME_ZONE") {
        Some(Value::Str(id)) => crate::format::zone::TimeZone::from_param(id),
        None | Some(Value::Null) => Ok(crate::format::zone::TimeZone::UTC),
        Some(other) => Err(Error::Data(format!("REPORT_TIME_ZONE is a {}, expected a time zone ID", other.type_name()))),
    }
}

/// A subreport, table or list without a hyphenation setting of its own hyphenates as the
/// report it is in does, unless it is handed one.
fn inherit_hyphenation(params: &mut HashMap<String, Value>, report: &Report, outer: &dyn Scope) {
    let own = report.parameters.iter().any(|p| p.name == crate::text::HYPHENATE);
    if let (false, Ok(v)) = (own, outer.param(crate::text::HYPHENATE)) {
        if !v.is_null() {
            params.entry(crate::text::HYPHENATE.into()).or_insert(v);
        }
    }
}

/// The parameters a report fills with: those given, the built-in ones, then the defaults of
/// the others (which may use earlier ones), as JasperReports resolves them before running the
/// report's query.
pub(crate) fn resolve_params(
    report: &Report,
    mut params: HashMap<String, Value>,
    env: &EvalEnv,
) -> Result<HashMap<String, Value>> {
    let env = report_env(report, &mut params, env);
    for name in ["REPORT_PARAMETERS_MAP", "REPORT_CONNECTION", "REPORT_DATA_SOURCE", "REPORT_SCRIPTLET", "REPORT_MAX_COUNT"] {
        params.entry(name.to_string()).or_insert(Value::Null);
    }
    // As JasperReports: the template's default time zone, else the machine's (UTC here).
    params
        .entry("REPORT_TIME_ZONE".into())
        .or_insert_with(|| Value::str(crate::format::zone::report_default(report).unwrap_or("UTC")));
    for p in report.parameters.iter().filter(|p| !ordered::is_setting(&p.name)) {
        if let Some(v) = params.remove(&p.name) {
            params.insert(p.name.clone(), p.class.coerce(v));
            continue;
        }
        let v = match &p.default {
            Some(e) => {
                let empty = HashMap::new();
                let ctx = Ctx {
                    record: None,
                    report,
                    params: &params,
                    vars: &[],
                    var_index: &empty,
                    page_number: 1,
                    column_number: 1,
                    master: None,
                };
                eval(e, &ctx, &env)?
            }
            None => Value::Null,
        };
        params.insert(p.name.clone(), v);
    }
    Ok(params)
}

/// The rows of a (sub)report's or dataset's query, run on the render's connection.
fn query_records(
    report: &Report,
    params: &HashMap<String, Value>,
    conn: &crate::sql::Shared,
    env: &EvalEnv,
    rows_left: Option<usize>,
) -> Result<Vec<Record>> {
    let params = resolve_params(report, params.clone(), env)?;
    let rows = crate::sql::query_rows(report, &params, conn.0.as_ref())?;
    match rows_left {
        Some(n) => rows.take(n).collect(),
        None => rows.collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// Filler

/// Options that affect evaluation.
pub struct FillOptions<'a> {
    pub env: EvalEnv<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Values {
    /// Previous record, committed variables (group footers).
    Old,
    /// Current record, committed variables.
    Committed,
    /// Current record, variables including the current record.
    Estimated,
}

struct Pending {
    page: usize,
    item: usize,
    text: DeferredText,
}

struct Filler<'a> {
    /// The report's time zone, while it is filled.
    _zone: crate::format::zone::ZoneGuard,
    report: &'a Report,
    /// See [`LayoutEnv::frame_styles`].
    frame_styles: HashMap<String, StyledParts>,
    rows: Rows<'a>,
    /// The dataset's `<filterExpression>` and `REPORT_MAX_COUNT` (see [`ordered`]).
    filter: Option<&'a Expr>,
    max_rows: Option<usize>,
    params: HashMap<String, Value>,
    fonts: &'a mut FontSet,
    images: &'a mut ImageStore,
    env: EvalEnv<'a>,
    defs: Vec<VarDef>,
    var_index: HashMap<String, usize>,
    committed: Vec<VarState>,
    estimated: Option<Vec<VarState>>,
    pages: Vec<PrintPage>,
    /// Pages already handed to the sink (the index of `pages[0]` in the document).
    page_base: usize,
    sink: Option<&'a mut dyn PageSink>,
    /// A page is waiting for a value that cannot be added to it later: nothing more is
    /// handed to the sink until that value is known.
    held: bool,
    limits: Limits,
    page_number: i32,
    offset_y: f32,
    /// Something other than page/column headers was printed on the current page.
    page_has_content: bool,
    /// The title is on the current page, above its columns (see [`Filler::page_used`]).
    under_title: bool,
    /// No group band, detail or summary has been printed on the current page, or column, yet
    /// (JasperReports' `isFirstPageBand` and `isFirstColumnBand`): a break at the top does nothing.
    first_on_page: bool,
    first_on_column: bool,
    /// `<break>` elements apply (see [`Filler::breaks`]).
    breaks_apply: bool,
    /// Subreport mode: a band has a break, which only a fill page by page follows.
    broken: bool,
    pending: Vec<Pending>,
    /// Elements evaluated at the end of the report ("page X of Y"), kept apart so the
    /// checks made on every page and group do not walk them.
    pending_final: Vec<Pending>,
    group_values: Vec<Option<Value>>,
    /// For variables with an `incrementType`: their state when their group (page, column)
    /// last ended. Each row is added to this, not to the running value, so the variable moves
    /// once per group: a count with `incrementType="Group"` counts groups.
    stepped: Vec<Option<VarState>>,
    groups_read_variables: bool,
    /// A band split across columns is being continued: its record has been counted.
    split_carry: bool,
    /// Lay out with [`LayoutEnv::split_tall`].
    split_tall: bool,
    /// The values group headers are printed again with on a new page.
    reprint_mode: Values,
    /// With `printOrder="Horizontal"`: the row of columns being filled (its top, its height).
    row: Option<(f32, f32)>,
    /// The height of each row filled so far, or, given beforehand, the height each row of a
    /// horizontal list ends with; and which row is being filled.
    row_heights: Vec<f32>,
    row_index: usize,
    /// Whether the column/page footer of the current page has been printed already.
    footers_done: bool,
    /// Groups from this index on are starting: their headers must not be reprinted by a
    /// page break they cause.
    starting_group: Option<usize>,
    /// Last value printed by each element with isPrintRepeatedValues="false".
    repeated: HashMap<usize, String>,
    /// Groups that changed with the current record (until its first detail band prints).
    changed_groups: Vec<String>,
    /// The outermost group that changed with the current record, until the next record is
    /// read (JasperReports' `JRFillGroup.hasChanged`): the groups from it on have ended.
    rupture: Option<usize>,
    /// Whether each group's footer has printed since its header last started
    /// (`JRFillGroup.isFooterPrinted`): a page or column that ends between the two settles
    /// the texts evaluated with the group that ended.
    footer_printed: Vec<bool>,
    /// Whether each group's header has printed since its last footer
    /// (`JRFillGroup.isHeaderPrinted`): those a new page or column may print again.
    header_printed: Vec<bool>,
    /// No row and no group footer yet on the page and on the column, whatever headers there are
    /// (JasperReports' `isNewPage` and `isNewColumn`): a group that starts one is there already.
    new_page: bool,
    new_column: bool,
    /// A detail band of the current record has printed.
    record_started: bool,
    /// The last record is on the current page (`JRVerticalFiller.hasDetailOnPage`).
    detail_on_page: bool,
    /// The next page is number 1 (`isResetPageNumber`).
    reset_page_number: bool,
    /// The bands that may have to move to the next page (see [`groups`]).
    kept: groups::Kept,
    /// The variables as the group footers left them, while the groups that ended start again,
    /// their headers print and the first record of the new ones: the values JasperReports
    /// ends a page with then (`JRExpression.EVALUATION_OLD`: a group's own variables keep
    /// their old value when it starts again, a page's and column's do not).
    old_vars: Option<Vec<VarState>>,
    /// The last band printed in this column was printed with the values of the record before
    /// (`Values::Old`, group footers), or nothing has printed in it yet: a page or column that
    /// ends before the next band ends with those values (JasperReports'
    /// `!isCrtRecordOnColumn`).
    ended_old: bool,
    /// Charts of the report and the data collected for each (by chart id).
    charts: Vec<&'a crate::chart::ChartElement>,
    chart_data: HashMap<usize, crate::chart::DataState>,
    /// The rows added to crosstabs over the report's own rows, with their variables.
    taken: TakenRows,
    /// Current column (multi-column reports) and where columns start on this page.
    column: u32,
    column_top: f32,
    /// The band being printed belongs to a column (detail, groups, column header/footer).
    in_column: bool,
    /// Subreport return values applied while printing the current record.
    returned: Vec<(usize, Calculation, Value)>,
    /// Subreport mode: one unbounded page, with the extent of every band recorded.
    flow: Option<Vec<FlowMark>>,
    /// The bands being printed are page or column headers.
    flow_header: bool,
    /// Subreport mode with a page footer that depends on the values: before each band, the
    /// page footer is laid out for a page that would end there (see `flow_footer`).
    flow_footers: bool,
    /// Something other than page and column headers has been printed in subreport mode.
    flow_started: bool,
    /// Subreport mode, in a subreport: where the page breaks right before the summary, the
    /// summary takes a page of its own (see `Filler::flow_summary_alone`).
    summary_alone: bool,
    /// Subreport mode: where the report this content is in breaks the page (`flow_break`).
    paging: FlowPaging,
    /// A subreport filled a page at a time (see [`fill_paged`]): its pages as tall as the room
    /// the report it is in gives it, its footers right below its content.
    sub: Option<SubPages>,
    /// A report filled without pagination: the strips of its one page (see
    /// [`crate::pagination`]).
    strips: Option<Strips>,
    /// The report has an Excel autofilter: the texts of its detail bands are marked as the rows
    /// of data it filters.
    filters: bool,
}

/// The page of a report filled without pagination, in strips: `Filler::pages` holds them, each
/// with positions from its own top, so that they stay exact however long the page is.
#[derive(Default)]
struct Strips {
    /// The heights of the strips in `Filler::pages`, but the last, still being filled.
    heights: std::collections::VecDeque<f32>,
    /// The height of the strips closed so far.
    above: f64,
    /// How tall the strip being filled has to be to look for its end again, when something in it
    /// reached below the last place it could have ended.
    wait: f32,
}

/// What a subreport filled a page at a time (see [`fill_paged`]) knows of its pages.
struct SubPages {
    /// The subreport's element is the first thing its report prints on the page it starts on.
    at_top: bool,
    /// The height of each page, in order (the room the report it is in has for it there); the
    /// pages after them are `then` tall.
    rooms: Vec<f32>,
    then: f32,
    /// On the current page: the lowest point the columns reached, and the bottom of the column
    /// footers printed so far.
    columns_bottom: f32,
    footers_bottom: f32,
    /// How far down each page is printed.
    extents: Vec<f32>,
    /// The room each page with no end needs (see [`PageHeights`]).
    needs: Vec<f32>,
}

/// Subreport mode: where the report the content is in breaks the page (see [`FlowBreaks`]
/// and `Filler::flow_break`).
#[derive(Default)]
struct FlowPaging {
    /// Bands put on the flow so far (page footers for a page that would end there left out).
    bands: usize,
    /// The breaks to make, before these bands (counted as `bands` counts them), in order.
    at: std::collections::VecDeque<usize>,
    /// Foresee the breaks after the last of `at` for pages with this room.
    room: Option<f32>,
    /// The breaks foreseen so far.
    foreseen: Vec<usize>,
    /// Whether a break was made, and since the last one: the height used on the page (the
    /// headers printed again included) and the bands on it.
    broken: bool,
    used: f32,
    page_bands: usize,
    /// The height of the page and column headers printed again on each page, and of the page
    /// footer last given.
    headers: f32,
    footer: f32,
    /// The page items evaluated later (see [`Delayed`]).
    delayed: Vec<usize>,
}

/// One band printed in subreport mode: its position and its range of page items. `footer`:
/// the page footer for a page that ends there, not part of the flow.
struct FlowMark {
    y: f32,
    height: f32,
    items: std::ops::Range<usize>,
    header: bool,
    footer: bool,
}

impl<'a> Filler<'a> {
    fn ctx_vars(&self, mode: Values) -> &[VarState] {
        match (mode, &self.estimated, &self.old_vars) {
            (Values::Estimated, Some(e), _) => e,
            (Values::Old, _, Some(old)) => old,
            _ => &self.committed,
        }
    }

    fn eval_with(&self, e: &Expr, vars: &[VarState], record: Option<&Record>) -> Result<Value> {
        let ctx = Ctx {
            record,
            report: self.report,
            params: &self.params,
            vars,
            var_index: &self.var_index,
            page_number: self.page_number,
            column_number: self.column as i32 + 1,
            master: None,
        };
        eval(e, &ctx, &self.env)
    }

    fn reset_var(&self, vars: &mut [VarState], i: usize) -> Result<()> {
        let initial = match &self.defs[i].initial {
            Some(e) => {
                let rec = self.rows.current();
                self.defs[i].class.coerce(self.eval_with(e, vars, rec)?)
            }
            None => Value::Null,
        };
        vars[i] = VarState { value: initial, ..Default::default() };
        Ok(())
    }

    /// Adds the current values to the datasets of charts whose increment matches.
    fn increment_charts(&mut self, pred: impl Fn(&crate::chart::Increment) -> bool, mode: Values) -> Result<()> {
        use crate::chart::DataKind;
        // Datasets take values from rows: with none read, there is nothing to add.
        if self.charts.is_empty() || self.rows.current().is_none() {
            return Ok(());
        }
        let record = self.rows.record(mode);
        let vars: Vec<VarState> = self.ctx_vars(mode).to_vec();
        let ctx = Ctx {
            record,
            report: self.report,
            params: &self.params,
            vars: &vars,
            var_index: &self.var_index,
            page_number: self.page_number,
            column_number: self.column as i32 + 1,
            master: None,
        };
        let env = &self.env;
        let ev = |e: &Option<Expr>| -> Result<Value> {
            match e {
                Some(e) => eval(e, &ctx, env),
                None => Ok(Value::Null),
            }
        };
        for ch in self.charts.clone() {
            let ds = &ch.dataset;
            if !pred(&ds.increment) || ds.run.is_some() {
                continue;
            }
            if let Some(w) = crate::chart::increment_when(ds) {
                if !condition(&eval(w, &ctx, env)?, env)? {
                    continue;
                }
            }
            let date = |v: Value| match v {
                Value::Date(d) => Some(d),
                _ => None,
            };
            for s in &ds.series {
                let state = self.chart_data.entry(ch.id).or_default();
                match ds.kind {
                    DataKind::Pie => {
                        if let (k, Some(v)) = (ev(&s.key)?, ev(&s.value)?.as_f64()) {
                            if !k.is_null() {
                                state.add_pie(k.to_java_string(), v);
                            }
                        }
                    }
                    DataKind::Xy => {
                        if let (Some(x), Some(y)) = (ev(&s.x)?.as_f64(), ev(&s.y)?.as_f64()) {
                            state.add_xy(ev(&s.series)?.to_java_string(), x, y);
                        }
                    }
                    DataKind::TimeSeries => {
                        if let (Some(t), Some(v)) = (date(ev(&s.period)?), ev(&s.value)?.as_f64()) {
                            let (a, b) = ds.time_period.bounds(t);
                            state.add_period(ev(&s.series)?.to_java_string(), a, b, v, true);
                        }
                    }
                    DataKind::TimePeriod => {
                        if let (Some(a), Some(b), Some(v)) = (date(ev(&s.start)?), date(ev(&s.end)?), ev(&s.value)?.as_f64()) {
                            state.add_period(
                                ev(&s.series)?.to_java_string(),
                                crate::chart::millis(a),
                                crate::chart::millis(b),
                                v,
                                false,
                            );
                        }
                    }
                    DataKind::Xyz => {
                        if let (Some(x), Some(y), Some(z)) = (ev(&s.x)?.as_f64(), ev(&s.y)?.as_f64(), ev(&s.z)?.as_f64()) {
                            state.add_xyz(ev(&s.series)?.to_java_string(), x, y, z);
                        }
                    }
                    DataKind::HighLow => {
                        if let Some(t) = date(ev(&s.date)?) {
                            let num = |e: &Option<Expr>| -> Result<f64> { Ok(ev(e)?.as_f64().unwrap_or(f64::NAN)) };
                            let item = [
                                crate::chart::millis(t),
                                num(&s.high)?,
                                num(&s.low)?,
                                num(&s.open)?,
                                num(&s.close)?,
                                num(&s.volume)?,
                            ];
                            state.add_ohlc(ev(&s.series)?.to_java_string(), item);
                        }
                    }
                    DataKind::Value => {
                        if let Some(v) = ev(&s.value)?.as_f64() {
                            state.value = Some(v);
                        }
                    }
                    DataKind::Gantt => {
                        if let (Some(a), Some(b)) = (date(ev(&s.start)?), date(ev(&s.end)?)) {
                            let task = ev(&s.task)?;
                            if task.is_null() {
                                continue;
                            }
                            let sub = ev(&s.subtask)?;
                            let percent = ev(&s.percent)?.as_f64();
                            state.add_gantt(
                                ev(&s.series)?.to_java_string(),
                                task.to_java_string(),
                                !sub.is_null(),
                                crate::chart::millis(a),
                                crate::chart::millis(b),
                                percent,
                            );
                        }
                    }
                    DataKind::Category => {
                        let (series, category) = (ev(&s.series)?, ev(&s.category)?);
                        if let Some(v) = ev(&s.value)?.as_f64() {
                            if !category.is_null() {
                                state.add_category(series.to_java_string(), category.to_java_string(), v);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Adds the current row, its variables just calculated, to the rows crosstabs over the
    /// report's rows take in (JasperReports increments element datasets as it calculates the
    /// variables of each row: `JRCalculator.calculateVariables`).
    fn take_row(&mut self) {
        if self.taken.on {
            let vars = self.estimated.as_deref().unwrap_or(&self.committed);
            self.taken.vars.push(vars.iter().map(|v| v.value.clone()).collect());
        }
    }

    /// A record already counted where its band began: the variables that just started again
    /// keep their new values instead of taking it in once more.
    fn carry_estimate(&mut self, pred: impl Fn(&ResetType) -> bool) {
        if let Some(est) = self.estimated.as_mut() {
            for (i, def) in self.defs.iter().enumerate() {
                if pred(&def.reset) {
                    est[i] = self.committed[i].clone();
                }
            }
        }
    }

    fn reset_where(&mut self, pred: impl Fn(&ResetType) -> bool) -> Result<()> {
        if self.taken.on {
            // Crosstabs reset with these start over: they take in the rows from here on.
            let taken = self.taken.vars.len();
            for (i, g) in self.report.groups.iter().enumerate() {
                if pred(&ResetType::Group(g.name.clone())) {
                    self.taken.groups[i] = taken;
                }
            }
            if pred(&ResetType::Page) {
                self.taken.page = taken;
            }
            if pred(&ResetType::Column) {
                self.taken.column = taken;
            }
        }
        for ch in &self.charts {
            if pred(&ch.dataset.reset) {
                self.chart_data.remove(&ch.id);
            }
        }
        let mut vars = std::mem::take(&mut self.committed);
        for i in 0..self.defs.len() {
            let stepped = self.stepped[i].is_some();
            // What ended takes its last value in, before anything starts again.
            if stepped && pred(&self.defs[i].increment) {
                self.stepped[i] = Some(vars[i].clone());
            }
            if matches!(self.defs[i].reset, ResetType::None) {
                // Never reset: instead, whenever other variables start again (a group, a page,
                // the report), it takes the value of its expression for the row at hand.
                // That is why it can be printed in a group header, which comes before the
                // row is added to anything.
                if let Some(e) = &self.defs[i].expression {
                    let value = self.eval_with(e, &vars, self.rows.record(self.reprint_mode))?;
                    vars[i].value = self.defs[i].class.coerce(value);
                }
            } else if pred(&self.defs[i].reset) {
                self.reset_var(&mut vars, i)?;
                if stepped {
                    self.stepped[i] = Some(vars[i].clone());
                }
                // A page's or column's variables start again for the old values too
                // (JRCalculator.initializeVariable sets their old value); a group's keep theirs.
                if let Some(old) =
                    self.old_vars.as_mut().filter(|_| matches!(self.defs[i].reset, ResetType::Page | ResetType::Column))
                {
                    old[i] = vars[i].clone();
                }
            }
        }
        self.committed = vars;
        Ok(())
    }

    /// Variables after adding the current record to `base`.
    fn calculate(&self, base: &[VarState]) -> Result<Vec<VarState>> {
        let mut vars = base.to_vec();
        let rec = self.rows.current();
        for (i, def) in self.defs.iter().enumerate() {
            let ev = match &def.expression {
                Some(e) => self.eval_with(e, &vars, rec)?,
                None => Value::Null,
            };
            if let Some(base) = &self.stepped[i] {
                vars[i] = base.clone();
            }
            update_var(&mut vars[i], def, ev);
        }
        Ok(vars)
    }

    fn layout(&mut self, band: &Band, mode: Values) -> Result<Option<BandLayout>> {
        self.layout_within(band, mode, None, 0.0, false)
    }

    /// Lays out a page footer (or last page footer) or a column footer. JasperReports fills
    /// them in their designed height and never lets them grow (`fillFixedBand`:
    /// `JRFillBand.fill()`, with the band's own height as the available height and overflow not
    /// allowed): their elements stretch only down to the band's bottom, texts are cut there, and
    /// what is pushed below it is not printed.
    fn layout_footer(&mut self, band: &Band, mode: Values) -> Result<Option<BandLayout>> {
        self.without_breaks(|f| f.layout_within(band, mode, Some(band.height), 0.0, true))
    }

    /// Lays out (with `lay`) a band that may already have been laid out for the same row, to
    /// see whether it fits or to cut it: the rows its subreports, tables, lists, charts and
    /// crosstabs read count once toward the row limit, however many times it is laid out.
    /// `charged` is what this band has counted so far (0 before its first layout).
    fn once<T>(&mut self, charged: &mut usize, lay: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let base = self.images.rows_read.saturating_sub(*charged);
        self.images.rows_read = base;
        let laid = lay(self);
        *charged = (*charged).max(self.images.rows_read.saturating_sub(base));
        self.images.rows_read = base.saturating_add(*charged);
        laid
    }

    /// Lays out a band, cut at `avail` points when given (what does not fit is dropped),
    /// and at least `min_height` tall; `fixed`: see [`LayoutEnv::fixed`].
    fn layout_within(
        &mut self,
        band: &Band,
        mode: Values,
        avail: Option<f32>,
        min_height: f32,
        fixed: bool,
    ) -> Result<Option<BandLayout>> {
        let record = self.rows.record(mode);
        let vars: Vec<VarState> = self.ctx_vars(mode).to_vec();
        let ctx = Ctx {
            record,
            report: self.report,
            params: &self.params,
            vars: &vars,
            var_index: &self.var_index,
            page_number: self.page_number,
            column_number: self.column as i32 + 1,
            master: None,
        };
        if let Some(pw) = &band.print_when {
            if !condition(&eval(pw, &ctx, &self.env)?, &self.env)? {
                return Ok(None);
            }
        }
        let breaks = self.breaks();
        let mut le = LayoutEnv {
            fonts: self.fonts,
            frame_styles: &mut self.frame_styles,
            images: self.images,
            repeated: &self.repeated,
            first_on_page: !self.page_has_content,
            changed_groups: &self.changed_groups,
            env: &self.env,
            scope: &ctx,
            charts: &self.chart_data,
            report: self.report,
            records: Taken { records: self.rows.seen(), rows: &self.taken, var_index: &self.var_index },
            min_height,
            split_tall: self.split_tall,
            fixed,
            measure: false,
            breaks,
        };
        let mut layout = layout_elements(&mut le, &band.elements, band.height, avail)?;
        self.plan_auto(&mut layout, record, &vars);
        Ok(Some(layout))
    }

    /// What `<break>` elements do in the band about to be laid out: nothing in the page and
    /// column headers and footers, where the report ignores pagination, and in subreport mode,
    /// whose page never ends (see `Filler::broken`).
    fn breaks(&self) -> Breaks {
        let on = self.breaks_apply && self.flow.is_none() && self.report.page_height < crate::pagination::UNPAGED_HEIGHT;
        // On a subreport's first page, whether its element is at the top of the report's page.
        let page_top = self.first_on_page && self.sub.as_ref().is_none_or(|s| s.at_top || self.pages.len() > 1);
        Breaks { on, page_top, column_top: self.first_on_column, ..Breaks::default() }
    }

    /// Lays out a band where `<break>` elements do nothing.
    fn without_breaks<T>(&mut self, lay: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let applied = std::mem::replace(&mut self.breaks_apply, false);
        let laid = lay(self);
        self.breaks_apply = applied;
        laid
    }

    /// Whether something is on the current page or column that the next one would not have
    /// above its bands: a band of the body, or the title. A band that does not fit under it
    /// goes on the next page or column rather than split here.
    fn page_used(&self) -> bool {
        self.page_has_content || self.under_title
    }

    /// Whether `band` prints: its printWhenExpression, with the values of `mode`.
    fn band_prints(&self, band: &Band, mode: Values) -> Result<bool> {
        let Some(pw) = &band.print_when else { return Ok(true) };
        let ctx = Ctx {
            record: self.rows.record(mode),
            report: self.report,
            params: &self.params,
            vars: self.ctx_vars(mode),
            var_index: &self.var_index,
            page_number: self.page_number,
            column_number: self.column as i32 + 1,
            master: None,
        };
        condition(&eval(pw, &ctx, &self.env)?, &self.env)
    }

    /// Lays out a list of elements (a band or the continuation of a split band).
    fn layout_elems(&mut self, elements: &[Element], design_h: f32, mode: Values, avail: Option<f32>) -> Result<BandLayout> {
        self.lay_out_elems(elements, design_h, mode, avail, false)
    }

    /// Lays out a list of elements whole when it fits in `space`; one that does not is only
    /// measured (see [`BandLayout::measured`]): the page cuts it, and what its subreports,
    /// tables and lists still have to print would be laid out for nothing, on every page they
    /// go on.
    fn layout_if_fits(&mut self, elements: &[Element], design_h: f32, mode: Values, space: f32) -> Result<BandLayout> {
        let measured = self.lay_out_elems(elements, design_h, mode, None, true)?;
        if measured.fits(space) {
            return self.layout_elems(elements, design_h, mode, None);
        }
        Ok(measured)
    }

    /// `full`, laid out to be printed if it was only measured.
    fn whole(
        &mut self,
        charged: &mut usize,
        full: BandLayout,
        elements: &[Element],
        design_h: f32,
        mode: Values,
    ) -> Result<BandLayout> {
        if !full.measured {
            return Ok(full);
        }
        self.once(charged, |f| f.without_breaks(|f| f.layout_elems(elements, design_h, mode, None)))
    }

    fn lay_out_elems(
        &mut self,
        elements: &[Element],
        design_h: f32,
        mode: Values,
        avail: Option<f32>,
        measure: bool,
    ) -> Result<BandLayout> {
        let record = self.rows.record(mode);
        let vars: Vec<VarState> = self.ctx_vars(mode).to_vec();
        let ctx = Ctx {
            record,
            report: self.report,
            params: &self.params,
            vars: &vars,
            var_index: &self.var_index,
            page_number: self.page_number,
            column_number: self.column as i32 + 1,
            master: None,
        };
        let breaks = self.breaks();
        let mut le = LayoutEnv {
            fonts: self.fonts,
            frame_styles: &mut self.frame_styles,
            images: self.images,
            repeated: &self.repeated,
            first_on_page: !self.page_has_content,
            changed_groups: &self.changed_groups,
            env: &self.env,
            scope: &ctx,
            charts: &self.chart_data,
            report: self.report,
            records: Taken { records: self.rows.seen(), rows: &self.taken, var_index: &self.var_index },
            min_height: 0.0,
            split_tall: self.split_tall,
            fixed: false,
            measure,
            breaks,
        };
        let mut layout = layout_elements(&mut le, elements, design_h, avail)?;
        self.plan_auto(&mut layout, record, &vars);
        Ok(layout)
    }

    /// Lays out what fits of `elements` in `space`. Where nothing fits on a page that has
    /// nothing on it yet, not even the title, tables, lists and subreports whose own height
    /// does not fit split there all the same, rather than wait for a page with more room that
    /// never comes.
    fn cut(&mut self, charged: &mut usize, elements: &[Element], design_h: f32, mode: Values, space: f32) -> Result<BandLayout> {
        let part = self.once(charged, |f| f.layout_elems(elements, design_h, mode, Some(space)))?;
        if !part.stuck() || self.page_used() {
            return Ok(part);
        }
        self.split_tall = true;
        let part = self.once(charged, |f| f.layout_elems(elements, design_h, mode, Some(space)));
        self.split_tall = false;
        part
    }

    fn plan_auto(&self, layout: &mut BandLayout, record: Option<&Record>, vars: &[VarState]) {
        for laid in &mut layout.items {
            if let Some(d) = laid.deferred.as_mut().filter(|d| d.time == EvaluationTime::Auto) {
                d.auto = Some(Box::new(self.auto_plan(d, record, vars)));
            }
        }
    }

    /// When each variable of an `evaluationTime="Auto"` element is to be read.
    fn auto_plan(&self, d: &DeferredText, record: Option<&Record>, vars: &[VarState]) -> Auto {
        let mut names = Vec::new();
        if let Deferred::Text(te) = &d.what {
            if let TextContent::Expression { expr, pattern_expr, .. } = &te.content {
                expr.iter().chain(pattern_expr.iter()).for_each(|e| e.variables(&mut names));
            }
        }
        // And what its style and PDF field property expressions read.
        if let Some(Expr::Method { args, .. }) = d.styled.as_deref().and_then(|(el, _)| later_style(el)) {
            args.iter().for_each(|e| e.variables(&mut names));
        }
        let mut waits: Vec<(EvaluationTime, Option<String>, Vec<usize>)> = Vec::new();
        for name in names {
            let index = self.var_index.get(&*name).copied();
            let (time, group) = match index.map(|i| &self.defs[i].reset) {
                Some(ResetType::None) => continue,
                Some(ResetType::Page) => (EvaluationTime::Page, None),
                Some(ResetType::Column) => (EvaluationTime::Column, None),
                Some(ResetType::Group(g)) => (EvaluationTime::Group, Some(g.clone())),
                // The report's variables, and the page number, which is only final at the end.
                _ => (EvaluationTime::Report, None),
            };
            let at = match waits.iter().position(|w| w.0 == time && w.1 == group) {
                Some(at) => at,
                None => {
                    waits.push((time, group, Vec::new()));
                    waits.len() - 1
                }
            };
            waits[at].2.extend(index);
        }
        Auto { record: record.cloned(), vars: vars.to_vec(), waits }
    }

    fn emit(&mut self, layout: BandLayout, y: f32) {
        self.broken |= layout.ignored_break && self.flow.is_some();
        for (key, value) in &layout.printed_values {
            self.repeated.insert(*key, value.clone());
        }
        for (name, calculation, value) in layout.returns.iter().cloned() {
            let Some(&i) = self.var_index.get(&name) else { continue };
            self.apply_return(i, calculation, value.clone());
            if self.estimated.is_some() {
                self.returned.push((i, calculation, value));
            }
        }
        // Refilled content ends: the values its earlier pages wait for are known.
        for (settle, all, delayed) in &layout.settled {
            settle.settle(all, delayed);
        }
        let r = self.report;
        let dx = r.margins.left + if self.in_column { self.column as f32 * (r.column_width + r.column_spacing) } else { 0.0 };
        let local = self.pages.len() - 1;
        let page = self.page_base + local;
        let first_item = self.pages[local].items.len();
        if let Some(s) = &mut self.sub {
            s.extents[local] = s.extents[local].max(y + layout.height);
        }
        if let Some(marks) = &mut self.flow {
            marks.push(FlowMark {
                y,
                height: layout.height,
                items: first_item..first_item + layout.items.len(),
                header: self.flow_header,
                footer: false,
            });
            self.flow_started |= !self.flow_header;
            self.paging.bands += 1;
            if self.flow_header {
                self.paging.headers += layout.height;
            } else {
                self.paging.used += layout.height;
                self.paging.page_bands += 1;
            }
        }
        for mut laid in layout.items {
            translate(&mut laid.item, dx, y);
            let idx = self.pages[local].items.len();
            if let Some(mut d) = laid.deferred {
                d.x += dx;
                d.y += y;
                if self.flow.is_some() {
                    self.paging.delayed.push(idx);
                }
                let list = if d.time == EvaluationTime::Report { &mut self.pending_final } else { &mut self.pending };
                list.push(Pending { page, item: idx, text: d });
            }
            self.pages[local].items.push(laid.item);
        }
    }

    /// In subreport mode, before a band that goes on the flow: the column and page footers
    /// JasperReports prints when the page ends right before that band (`fillPageBreak`), with
    /// the values of that moment, the running totals so far rather than the final ones. The
    /// page the content is cut on takes the ones for where it is cut (`Segment::footer`). Their
    /// `evaluationTime="Page"` and `"Column"` values are those of that moment too; the others
    /// are filled in when their time comes, as everywhere else.
    fn flow_footer(&mut self, mode: Values) -> Result<()> {
        if !self.flow_footers || !self.flow_started {
            return Ok(());
        }
        let mode = self.page_end_values(mode);
        let (height, laid) = self.page_end_footers(mode)?.unwrap_or_default();
        self.paging.footer = height;
        let local = self.pages.len() - 1;
        let page = self.page_base + local;
        let first_item = self.pages[local].items.len();
        let (dx, y) = (self.report.margins.left, self.offset_y);
        let mut now = Vec::new();
        for mut laid in laid {
            translate(&mut laid.item, dx, y);
            let item = self.pages[local].items.len();
            if let Some(mut text) = laid.deferred {
                text.x += dx;
                text.y += y;
                self.paging.delayed.push(item);
                let p = Pending { page, item, text };
                if p.text.time == EvaluationTime::Report {
                    self.pending_final.push(p);
                } else {
                    now.push(p);
                }
            }
            self.pages[local].items.push(laid.item);
        }
        if let Some(marks) = &mut self.flow {
            marks.push(FlowMark { y, height, items: first_item..self.pages[local].items.len(), header: false, footer: true });
        }
        // The page ends here: its own values are known.
        let others = std::mem::replace(&mut self.pending, now);
        let resolved = self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode);
        let mut waiting = std::mem::replace(&mut self.pending, others);
        self.pending.append(&mut waiting);
        resolved
    }

    /// In subreport mode, what JasperReports prints where a page ends (`fillPageBreak`): the
    /// column footer right after the content (`fillColumnFooter` takes the current position as
    /// the column footer's in a subreport, floating or not), then the page footer right below
    /// it, both in their designed height. Their height together and their items, the page
    /// footer's moved below the column footer; `None` when neither prints.
    fn page_end_footers(&mut self, mode: Values) -> Result<Option<(f32, Vec<Laid>)>> {
        let r = self.report;
        let mut laid_out = None;
        for band in [r.column_footer.as_ref(), r.page_footer.as_ref()].into_iter().flatten() {
            if let Some(l) = self.layout_footer(band, mode)? {
                let (height, items) = laid_out.get_or_insert((0.0, Vec::new()));
                for mut laid in l.items {
                    translate(&mut laid.item, 0.0, *height);
                    if let Some(d) = &mut laid.deferred {
                        d.y += *height;
                    }
                    items.push(laid);
                }
                *height += l.height;
            }
        }
        Ok(laid_out)
    }

    /// In subreport mode, before a band `height` points tall that goes on the flow (after
    /// `flow_footer`): where the report this content is in breaks the page before it, page and
    /// column variables start again, as on a page of its own (JasperReports fills a subreport
    /// or table a page at a time, at its master's page and column breaks, and resets both kinds
    /// at each). After the breaks given, one is foreseen where the band would not fit a
    /// page of the room given, with room left for the page footer, as the content is cut.
    /// Whether the variables started again: the band is then laid out again with them.
    fn flow_break(&mut self, height: f32, mode: Values) -> Result<bool> {
        let p = &mut self.paging;
        let given = p.at.front().is_some_and(|&b| b <= p.bands);
        let foreseen = !given
            && p.broken
            && p.at.is_empty()
            && p.page_bands > 0
            && p.room.is_some_and(|room| p.used + height + p.footer > room + 1e-3);
        if !given && !foreseen {
            return Ok(false);
        }
        while p.at.front().is_some_and(|&b| b <= p.bands) {
            p.at.pop_front();
        }
        if foreseen {
            p.foreseen.push(p.bands);
        }
        p.broken = true;
        p.used = p.headers;
        p.page_bands = 0;
        // The page ends: what its texts evaluated with it wait for is known.
        let mode = self.page_end_values(mode);
        self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode)?;
        self.reset_where(|r| matches!(r, ResetType::Page | ResetType::Column))?;
        if self.estimated.is_some() {
            self.estimated = Some(self.calculate(&self.committed.clone())?);
            for (i, calculation, value) in self.returned.clone() {
                self.apply_return(i, calculation, value);
            }
        }
        Ok(true)
    }

    /// The values of a page that ends before a band laid out with `mode`: before a detail band,
    /// the record before it, unless a group starts with this one (JRVerticalFiller.fillDetail).
    fn page_end_values(&self, mode: Values) -> Values {
        match mode {
            Values::Estimated if self.changed_groups.is_empty() => Values::Old,
            Values::Estimated => Values::Committed,
            m => m,
        }
    }

    /// Sets a variable from a subreport return value. The variables seen by the record being
    /// printed are updated; like JasperReports, other variables computed from it only see the
    /// new value from the next record on.
    fn apply_return(&mut self, i: usize, calculation: Calculation, value: Value) {
        let mut def = self.defs[i].clone();
        def.calculation = match calculation {
            Calculation::System => Calculation::Nothing,
            c => c,
        };
        let vars = match &mut self.estimated {
            Some(est) => est,
            None => &mut self.committed,
        };
        update_var(&mut vars[i], &def, value);
    }

    /// Hands the pages filled so far to the sink (called when a page is finished and at the
    /// end, `all`). A page still waiting for a value goes only if the sink can add to it
    /// later and nothing drawn after that value would end up underneath it.
    fn flush_pages(&mut self, all: bool) -> Result<()> {
        let Some(sink) = self.sink.as_deref_mut() else { return Ok(()) };
        if self.held && !all {
            return Ok(());
        }
        let mut n = 0;
        while n < self.pages.len() {
            let abs = self.page_base + n;
            let items = &self.pages[n].items;
            let mut waiting = [&self.pending, &self.pending_final]
                .into_iter()
                .flat_map(|list| list.iter().rev().take_while(move |p| p.page >= abs).filter(move |p| p.page == abs))
                .peekable();
            if waiting.peek().is_some() && !(sink.accepts_late() && waiting.all(|p| stands_alone(items, p))) {
                self.held = true;
                break;
            }
            n += 1;
        }
        for page in self.pages.drain(..n) {
            match &mut self.strips {
                Some(s) => sink.strip(page, s.heights.pop_front().unwrap_or_default(), self.fonts)?,
                None => sink.page(page, self.fonts)?,
            }
        }
        self.page_base += n;
        Ok(())
    }

    fn document(mut self) -> PrintDocument {
        let mut doc = PrintDocument {
            name: self.report.name.clone(),
            page_width: self.report.page_width,
            page_height: self.report.page_height,
            landscape: self.report.landscape,
            pdf: self.report.pdf.clone(),
            office: self.report.office.clone(),
            pages: Vec::new(),
        };
        match self.close_strips() {
            Some(height) => {
                let heights = self.strips.map(|s| s.heights).unwrap_or_default();
                doc.page_height = height;
                doc.pages = crate::pagination::join(self.pages.into_iter().zip(heights));
            }
            None => doc.pages = self.pages,
        }
        doc
    }

    /// Without pagination: starts a new strip of the page when the one being filled is tall
    /// enough, right where the first element of `next`, the band about to be printed, starts.
    /// An element starts there anyway, so the grid of a spreadsheet is cut in the same rows as
    /// with the whole page at once.
    fn next_strip(&mut self, next: &BandLayout) -> Result<()> {
        use crate::pagination::{edges, STRIP_HEIGHT};
        let Some(wait) = self.strips.as_ref().map(|s| s.wait) else { return Ok(()) };
        if self.offset_y < STRIP_HEIGHT.max(wait) {
            return Ok(());
        }
        // A sink that only draws needs no care: a drawing may go past the end of its strip.
        let grid = !self.images.skip_cells;
        let of = |l: &Laid| l.deferred.as_ref().map_or_else(|| edges(&l.item), |d| Some((d.y, d.y + d.h)));
        let top = if grid { next.items.iter().filter_map(of).map(|(top, _)| top).fold(f32::INFINITY, f32::min) } else { 0.0 };
        if !(top.is_finite() && top >= 0.0) {
            return Ok(());
        }
        let at = self.offset_y + top;
        let cut = (at + 1e-3).floor();
        // Not where an edge would be rounded to another point, unless the strip is getting long.
        if grid && at - cut > 2e-3 && self.offset_y < 4.0 * STRIP_HEIGHT {
            return Ok(());
        }
        let local = self.pages.len() - 1;
        let page = self.page_base + local;
        let above = |bottom: f32| bottom <= at + 1e-3;
        let clear = !grid
            || self.pages[local].items.iter().filter_map(edges).all(|(_, b)| above(b))
                && [&self.pending, &self.pending_final]
                    .into_iter()
                    .all(|list| list.iter().rev().take_while(|p| p.page >= page).all(|p| above(p.text.y + p.text.h)));
        if !clear {
            if let Some(s) = &mut self.strips {
                s.wait = self.offset_y + STRIP_HEIGHT;
            }
            return Ok(());
        }
        if let Some(s) = &mut self.strips {
            s.wait = 0.0;
            s.heights.push_back(cut);
            s.above += cut as f64;
        }
        self.flush_pages(false)?;
        check_time(self.images)?;
        self.pages.push(PrintPage::default());
        self.offset_y -= cut;
        Ok(())
    }

    /// Without pagination, at the end of the report: ends the last strip under what was
    /// printed, with the bottom margin (JasperReports' `usedPageHeight`), and gives the height of
    /// the page. `None` for a report with pages.
    fn close_strips(&mut self) -> Option<f32> {
        let margins = &self.report.margins;
        let s = self.strips.as_mut()?;
        let empty = margins.top + margins.bottom;
        if self.page_base + self.pages.len() == 0 {
            return Some(empty);
        }
        if s.heights.len() < self.pages.len() {
            let mut last = self.offset_y + margins.bottom;
            if s.above == 0.0 {
                last = last.max(empty);
            }
            s.heights.push_back(last);
            s.above += last as f64;
        }
        Some(s.above as f32)
    }

    fn page_footer_band(&self, last: bool) -> Option<&'a Band> {
        if last {
            self.report.last_page_footer.as_ref().or(self.report.page_footer.as_ref())
        } else {
            self.report.page_footer.as_ref()
        }
    }

    /// Lowest y a body band may reach on the current page.
    fn body_limit(&self) -> f32 {
        if self.flow.is_some() {
            return f32::INFINITY;
        }
        let r = self.report;
        let pf = r.page_footer.as_ref().map(|b| b.height).unwrap_or(0.0);
        let cf = r.column_footer.as_ref().map(|b| b.height).unwrap_or(0.0);
        let limit = self.page_height() - r.margins.bottom - pf - cf;
        match &self.sub {
            // In a subreport, the columns after the first end where it ended, level with its
            // column footer.
            Some(s) if self.column > 0 && !r.horizontal => limit.min(s.columns_bottom),
            _ => limit,
        }
    }

    /// The room for a band down to `limit`. In a subreport laid out as if all of it went on one
    /// page (see `run_subreport`), a page never ends, but a break ends it: the page is then
    /// taller than any page, and what the subreport is in fills it again for the room it has.
    fn band_space(&mut self, limit: f32) -> f32 {
        if limit.is_finite() {
            return limit - self.offset_y;
        }
        let page = self.pages.len().saturating_sub(1);
        if let Some(s) = &mut self.sub {
            s.rooms.resize(page, f32::INFINITY);
            s.rooms.push(BROKEN_HEIGHT);
        }
        BROKEN_HEIGHT - self.offset_y
    }

    /// Whether a band that does not fit an empty column goes on in the next one rather than
    /// being split there: on the first page of a subreport filled a page at a time, which is
    /// as tall as the room left where it starts, as JasperReports breaks the column whenever
    /// the band does not fit (`JRVerticalFiller.fillDetail`). The pages after it are as tall as
    /// the room the report it is in has on a page of its own: what does not fit them is split
    /// or printed whole, as in a report.
    fn moves_on_from_empty(&self) -> bool {
        self.sub.is_some() && self.pages.len() == 1 && self.page_height().is_finite()
    }

    /// The height of the current page: the report's, or in a subreport filled a page at a time,
    /// the room the report it is in has for it.
    fn page_height(&self) -> f32 {
        match &self.sub {
            Some(s) => s.rooms.get(self.pages.len().saturating_sub(1)).copied().unwrap_or(s.then),
            None => self.report.page_height,
        }
    }

    fn new_page(&mut self) -> Result<()> {
        if self.flow.is_some() {
            // Subreport mode has a single page that grows with the content.
            if self.pages.is_empty() {
                self.pages.push(PrintPage::default());
                self.page_number = 1;
                self.offset_y = self.report.margins.top;
            }
            return Ok(());
        }
        if self.sub.is_some() && !self.pages.is_empty() && !self.page_height().is_finite() && self.breaks().on {
            // In a subreport laid out as if all of it went on one page, a page that ends is taller
            // than any: it is laid out again for the room it is given.
            self.band_space(f32::INFINITY);
        }
        self.flush_pages(false)?;
        self.limits.check_pages(self.page_base + self.pages.len() + 1)?;
        check_time(self.images)?;
        self.pages.push(PrintPage::default());
        if let Some(s) = &mut self.sub {
            s.columns_bottom = 0.0;
            s.footers_bottom = 0.0;
            s.extents.push(0.0);
        }
        self.page_number = if std::mem::take(&mut self.reset_page_number) { 1 } else { self.page_number + 1 };
        self.column = 0;
        self.offset_y = self.report.margins.top;
        self.page_has_content = false;
        self.under_title = false;
        self.first_on_page = true;
        self.first_on_column = true;
        self.ended_old = true;
        self.footers_done = false;
        if self.page_base + self.pages.len() > 1 {
            self.reset_where(|r| matches!(r, ResetType::Page | ResetType::Column))?;
            if self.split_carry {
                self.carry_estimate(|r| matches!(r, ResetType::Page | ResetType::Column));
            } else if self.estimated.is_some() {
                // Re-estimate the record being moved to this page with page variables reset.
                self.estimated = Some(self.calculate(&self.committed.clone())?);
                for (i, calculation, value) in self.returned.clone() {
                    self.apply_return(i, calculation, value);
                }
            }
        }
        if let Some(bg) = &self.report.background {
            if let Some(l) = self.layout(bg, Values::Committed)? {
                let y = self.report.margins.top;
                self.emit(l, y);
                // The background does not make a subreport's page taller.
                if let Some(e) = self.sub.as_mut().and_then(|s| s.extents.last_mut()) {
                    *e = 0.0;
                }
            }
        }
        Ok(())
    }

    fn print_band_at_offset(&mut self, band: &Band, mode: Values) -> Result<()> {
        let mut laid = self.without_breaks(|f| f.layout(band, mode))?;
        if let Some(height) = laid.as_ref().filter(|_| self.flow.is_some() && !self.flow_header).map(|l| l.height) {
            if self.flow_break(height, mode)? {
                laid = self.without_breaks(|f| f.layout(band, mode))?;
            }
        }
        if let Some(l) = laid {
            let h = l.height;
            let y = self.offset_y;
            self.emit(l, y);
            self.offset_y += h;
            self.ended_old = mode == Values::Old;
        }
        Ok(())
    }

    /// Prints the title. A title taller than what is left of the page, down to its bottom
    /// margin, goes on on the next pages, which get no page header or footer of their own
    /// (as in JasperReports).
    fn print_title(&mut self, band: &Band) -> Result<()> {
        let mut charged = 0;
        let Some(full) = self.once(&mut charged, |f| f.layout(band, Values::Committed))? else { return Ok(()) };
        self.ended_old = false;
        let limit = self.page_height() - self.report.margins.bottom;
        if self.flow.is_some() || full.fits(limit - self.offset_y) {
            let (y, h) = (self.offset_y, full.height);
            self.emit(full, y);
            self.offset_y += h;
            self.under_title = self.flow.is_none() && h > 0.0;
            return Ok(());
        }
        let mut elements: Vec<Element> = band.elements.clone();
        let mut design_h = band.height;
        let mut first = Some(full);
        loop {
            let space = self.band_space(limit);
            let part = self.cut(&mut charged, &elements, design_h, Values::Committed, space)?;
            if part.stuck() && !part.has_break {
                // Nothing fits even on a new page: print it whole rather than loop forever.
                let whole = match first.take().filter(|l| !l.measured) {
                    Some(l) => l,
                    None => self.once(&mut charged, |f| {
                        f.without_breaks(|f| f.layout_elems(&elements, design_h, Values::Committed, None))
                    })?,
                };
                let (y, h) = (self.offset_y, whole.height);
                self.emit(whole, y);
                self.offset_y += h;
                return Ok(());
            }
            first = None;
            // After a break, the space left under it is enough to need another page
            // (`title.willOverflow`).
            let goes_on = part.has_break && part.rest.is_some();
            let rest = part.rest.clone().unwrap_or_default();
            let keep_top = part.rest_reprints;
            let (y, h) = (self.offset_y, part.height);
            self.emit(part, y);
            self.offset_y += h;
            self.ended_old = false;
            if rest.is_empty() && !goes_on {
                self.under_title = h > 0.0;
                return Ok(());
            }
            self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), Values::Committed)?;
            self.new_page()?;
            if rest.is_empty() {
                return Ok(());
            }
            elements = rest;
            let moved = if keep_top { 0.0 } else { move_to_top(&mut elements) };
            design_h = (design_h - moved).max(0.0);
        }
    }

    fn page_headers(&mut self) -> Result<()> {
        let r = self.report;
        // Under a title, or on the first page of a subreport, there may be no room for them.
        let may_move = self.moves_on_from_empty() || self.under_title;
        if may_move && r.page_header.as_ref().is_some_and(|ph| self.offset_y + ph.height > self.body_limit() + 1e-3) {
            // No room for the page header: JasperReports prints nothing more on the page and goes
            // on on the next one.
            self.footers_done = true;
            self.new_page()?;
            return self.page_headers();
        }
        self.flow_header = true;
        if let Some(b) = &self.report.page_header {
            self.print_band_at_offset(b, Values::Committed)?;
        }
        self.column_top = self.offset_y;
        let no_room = self.report.column_header.as_ref().is_some_and(|ch| self.offset_y + ch.height > self.body_limit() + 1e-3);
        if no_room && may_move {
            // No room for the column header: JasperReports ends the page there, with its page
            // footer (right below the page header in a subreport).
            self.flow_header = false;
            if let Some(pf) = self.page_footer_band(false) {
                if let Some(l) = self.layout_footer(pf, Values::Committed)? {
                    let y = match self.sub {
                        Some(_) => self.offset_y,
                        None => r.page_height - r.margins.bottom - pf.height,
                    };
                    self.emit(l, y);
                }
            }
            self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), Values::Committed)?;
            self.footers_done = true;
            self.new_page()?;
            return self.page_headers();
        }
        if self.report.horizontal {
            // Every column has its header at once: the rows run across them.
            let mut bottom = self.column_top;
            for c in 0..self.report.column_count.max(1) {
                self.column = c;
                self.offset_y = self.column_top;
                self.column_header()?;
                bottom = bottom.max(self.offset_y);
            }
            self.column = 0;
            self.offset_y = bottom;
        } else {
            self.column_header()?;
        }
        self.flow_header = false;
        self.new_page = true;
        self.detail_on_page = false;
        self.reprint_group_headers(true)
    }

    /// Prints the headers of the groups that go on again, at the top of a new page (`page`) or
    /// column: those of the groups that have started and not ended (`fillGroupHeadersReprint`).
    fn reprint_group_headers(&mut self, page: bool) -> Result<()> {
        let limit = self.starting_group.unwrap_or(self.report.groups.len());
        for (gi, g) in self.report.groups.iter().enumerate().take(limit) {
            if self.kept.header_moves(gi) {
                break;
            }
            // Across the page there are no new columns (JRHorizontalFiller has only the first).
            let each_column = !self.report.horizontal && self.kept.setting(gi).reprint_header_on_each_column;
            let again = (page && g.reprint_header_on_each_page) || each_column;
            // One that did not change with the last record counts as going on, even once its
            // footer has printed at the end of the report (`hasChanged`).
            let changed = self.rupture.map_or(self.rows.count <= 1, |from| gi >= from);
            if again && (self.header_printed[gi] || !changed) {
                for b in &g.header {
                    self.print_band_at_offset(b, self.reprint_mode)?;
                    // (JRVerticalFiller.fillGroupHeaderReprint.)
                    self.first_on_column &= self.report.column_count <= 1;
                }
            }
        }
        Ok(())
    }

    fn page_footers(&mut self, last: bool, mode: Values) -> Result<()> {
        if self.footers_done {
            return Ok(());
        }
        self.footers_done = true;
        self.increment_charts(|i| *i == crate::chart::Increment::Page, mode)?;
        let r = self.report;
        let footer = self.page_footer_band(last);
        if self.flow.is_some() {
            // Subreport mode: footers follow the content.
            for band in [r.column_footer.as_ref(), footer].into_iter().flatten() {
                if let Some(l) = self.layout_footer(band, mode)? {
                    let (y, h) = (self.offset_y, l.height);
                    self.emit(l, y);
                    self.offset_y += h;
                }
            }
            return self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode);
        }
        if self.strips.is_some() {
            // Without pagination (`fillColumnFooter` and `fillPageFooter` with
            // `ignorePagination`): the column footers right under the content, side by side in a
            // report filled across, then the page footer.
            self.end_row();
            let mut h: f32 = 0.0;
            if let Some(cf) = &r.column_footer {
                for c in 0..if r.horizontal { r.column_count.max(1) } else { 1 } {
                    self.column = c;
                    if let Some(l) = self.layout_footer(cf, mode)? {
                        h = h.max(l.height);
                        self.in_column = true;
                        self.emit(l, self.offset_y);
                        self.in_column = false;
                    }
                }
                self.column = 0;
            }
            self.offset_y += h;
            if let Some(pf) = footer {
                if let Some(l) = self.layout_footer(pf, mode)? {
                    let (y, h) = (self.offset_y, l.height);
                    self.emit(l, y);
                    self.offset_y += h;
                }
            }
            return self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode);
        }
        let pf_h = footer.map(|b| b.height).unwrap_or(0.0);
        if r.horizontal {
            self.end_row();
            for c in 0..r.column_count.max(1) {
                self.column = c;
                self.column_footer(mode, pf_h)?;
            }
            self.column = 0;
        } else {
            self.column_footer(mode, pf_h)?;
        }
        if let Some(pf) = footer {
            if let Some(l) = self.layout_footer(pf, mode)? {
                let y = match &self.sub {
                    // In a subreport, right below the column footers, else the columns.
                    Some(s) => s.footers_bottom.max(s.columns_bottom),
                    None => r.page_height - r.margins.bottom - pf_h,
                };
                self.emit(l, y);
            }
        }
        self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode)?;
        Ok(())
    }

    fn column_header(&mut self) -> Result<()> {
        if let Some(b) = &self.report.column_header {
            self.in_column = true;
            let r = self.print_band_at_offset(b, Values::Committed);
            self.in_column = false;
            r?;
        }
        self.new_column = true;
        Ok(())
    }

    /// The column footer of the current column: at the bottom of the column, or right after
    /// its content with isFloatColumnFooter.
    fn column_footer(&mut self, mode: Values, page_footer_h: f32) -> Result<()> {
        let r = self.report;
        if let Some(s) = &mut self.sub {
            s.columns_bottom = s.columns_bottom.max(self.offset_y);
        }
        let limit = match &self.sub {
            Some(s) => s.columns_bottom,
            None => r.page_height - r.margins.bottom - page_footer_h - r.column_footer.as_ref().map_or(0.0, |b| b.height),
        };
        self.settle_footers(limit);
        if let Some(cf) = &r.column_footer {
            let y = match &self.sub {
                // In a subreport, below the lowest point the columns reached on the page: a
                // column footer is level with those of the columns before it.
                Some(s) if !r.float_column_footer => s.columns_bottom,
                _ if r.float_column_footer => self.offset_y,
                _ => r.page_height - r.margins.bottom - page_footer_h - cf.height,
            };
            if let Some(l) = self.layout_footer(cf, mode)? {
                let h = l.height;
                let first = self.pages.last().map_or(0, |p| p.items.len());
                self.in_column = true;
                self.emit(l, y);
                self.in_column = false;
                if r.float_column_footer {
                    self.float_footer(first, y);
                }
                if let Some(s) = &mut self.sub {
                    s.footers_bottom = s.footers_bottom.max(y + h);
                }
            }
        }
        Ok(())
    }

    /// Moves on to the next column, or to the next page after the last column.
    fn column_break(&mut self, mode: Values) -> Result<()> {
        self.column_break_to(mode, mode)
    }

    /// [`Filler::column_break`], the column (and page) that ends taking the values `ended`,
    /// the new one `next` (JasperReports' `evalPrevPage` and `evalNextPage`).
    fn column_break_to(&mut self, ended: Values, next: Values) -> Result<()> {
        if self.flow.is_some() || self.strips.is_some() {
            return Ok(());
        }
        // Across the columns, a new column means a new page: the columns are one row.
        if self.column + 1 >= self.report.column_count.max(1) || self.report.horizontal {
            self.end_row();
            return self.page_break_to(ended, next);
        }
        let pf_h = self.page_footer_band(false).map(|b| b.height).unwrap_or(0.0);
        let mut moving = self.keep_until_here();
        self.column_footer(ended, pf_h)?;
        self.resolve_ended_groups(ended)?;
        self.take_moving(&mut moving);
        self.column += 1;
        self.offset_y = self.column_top;
        self.page_has_content = false;
        self.first_on_column = true;
        self.ended_old = true;
        self.reset_where(|r| matches!(r, ResetType::Column))?;
        if self.split_carry {
            self.carry_estimate(|r| matches!(r, ResetType::Column));
        } else if self.estimated.is_some() {
            self.estimated = Some(self.calculate(&self.committed.clone())?);
            for (i, calculation, value) in self.returned.clone() {
                self.apply_return(i, calculation, value);
            }
        }
        self.column_header()?;
        self.reprint_mode = if next == Values::Old { Values::Old } else { Values::Committed };
        self.in_column = true;
        let printed = self.reprint_group_headers(false);
        self.in_column = false;
        self.reprint_mode = Values::Committed;
        printed?;
        self.put_moving(moving);
        Ok(())
    }

    /// With `printOrder="Horizontal"`: the detail bands of the current record, in the next
    /// column of the current row, or at the start of a new row. JasperReports does not let
    /// them grow there (`JRHorizontalFiller.fillDetail` fills them with `fillFixedBand`): they
    /// are laid out as page footers are, see [`Filler::layout_footer`]. It also checks each
    /// band for room on its own: one that does not fit goes on at the top of the next page, in
    /// the first column, the record's earlier bands staying where they are (and the record
    /// counted on the page it started on).
    fn print_detail_across(&mut self) -> Result<()> {
        let r = self.report;
        if self.row.is_none() {
            self.row = Some((self.offset_y, 0.0));
            self.column = 0;
        }
        let (mut top, mut height) = self.row.unwrap_or((self.offset_y, 0.0));
        let mut y = top;
        // In a report, JasperReports does not let a band in a row grow; in a list it does,
        // and every cell of a row is as tall as the tallest (see `fill_flow`).
        let (fixed, min) = match self.flow {
            Some(_) => (false, self.row_heights.get(self.row_index).copied().filter(|_| r.detail.len() == 1).unwrap_or(0.0)),
            None => (true, 0.0),
        };
        let mut started = false;
        let mut page_break = false;
        self.in_column = true;
        for band in &r.detail {
            let avail = fixed.then_some(band.height);
            let Some(mut l) = self.layout_within(band, Values::Estimated, avail, min, fixed)? else { continue };
            if self.strips.is_some() && !started && self.column == 0 {
                self.next_strip(&l)?;
                (top, y) = (self.offset_y, self.offset_y);
            }
            if fixed && (self.page_used() || self.moves_on_from_empty()) && y + band.height > self.body_limit() + 1e-3 {
                self.in_column = false;
                self.row = Some((top, height.max(y - top)));
                self.end_row();
                if started {
                    self.split_carry = true;
                    let broken = self.page_break(Values::Estimated);
                    self.split_carry = false;
                    broken?;
                } else {
                    self.page_break_to(self.break_values(Values::Estimated), Values::Committed)?;
                }
                // The row starts again in the first column (JRHorizontalFiller.fillColumnHeaders).
                self.in_column = true;
                self.column = 0;
                (top, height) = (self.offset_y, 0.0);
                self.row = Some((top, height));
                y = top;
                match self.layout_within(band, Values::Estimated, avail, min, fixed)? {
                    Some(again) => l = again,
                    None => continue,
                }
            }
            if !started {
                self.keep_detail_from(y);
            }
            // The next band goes below the designed height of this one, even when blank
            // lines were removed from it (fillFixedBand, which does not let it shrink).
            let h = if fixed { band.height } else { l.height };
            page_break |= l.page_break;
            self.emit_body(l, y, band);
            y += h;
            self.keep_detail_to(y);
            started = true;
            self.page_has_content = true;
            self.first_on_page = false;
            self.first_on_column = false;
            self.ended_old = false;
        }
        if page_break {
            // What is under a break in a band that may not grow is not printed; the row ends
            // there (JRFillBreak.prepare moves on to the last column).
            self.column = r.column_count.max(1) - 1;
        }
        self.in_column = false;
        if started {
            self.keep_row();
        }
        self.row = Some((top, height.max(y - top)));
        self.column += 1;
        if self.column >= r.column_count.max(1) {
            self.end_row();
        }
        Ok(())
    }

    /// Ends the row of columns being filled, if any: what follows goes below it.
    fn end_row(&mut self) {
        if let Some((top, height)) = self.row.take() {
            self.offset_y = top + height;
            self.column = 0;
            if self.row_index >= self.row_heights.len() {
                self.row_heights.push(height);
            }
            self.row_index += 1;
        }
    }

    fn page_break(&mut self, mode: Values) -> Result<()> {
        self.page_break_to(mode, mode)
    }

    /// [`Filler::page_break`], the page that ends taking the values `ended`, the new one
    /// `next` (see [`Filler::column_break_to`]).
    fn page_break_to(&mut self, ended: Values, next: Values) -> Result<()> {
        if self.flow.is_some() || self.strips.is_some() {
            return Ok(());
        }
        self.row = None;
        let mut moving = self.keep_until_here();
        self.page_footers(false, ended)?;
        self.resolve_ended_groups(ended)?;
        self.take_moving(&mut moving);
        // Group headers printed again on the new page show the groups being ended when the
        // break came in their footers.
        self.reprint_mode = if next == Values::Old { Values::Old } else { Values::Committed };
        let started = self.new_page();
        if let Err(e) = started {
            self.reprint_mode = Values::Committed;
            return Err(e);
        }
        let printed = self.page_headers();
        self.reprint_mode = Values::Committed;
        printed?;
        self.put_moving(moving);
        Ok(())
    }

    /// Puts (part of) a body band on the page. The texts of a detail band under an autofilter are
    /// marked as rows of data, which it ends with.
    fn emit_body(&mut self, mut layout: BandLayout, y: f32, band: &Band) {
        if self.filters && self.report.detail.iter().any(|b| std::ptr::eq(b, band)) {
            for laid in &mut layout.items {
                match &mut laid.deferred {
                    Some(d) => d.data = true,
                    None => {
                        crate::print::mark_data(&mut laid.item);
                    }
                }
            }
        }
        self.emit(layout, y);
    }

    /// Prints a body band. When it does not fit, it either moves to the next page or, like
    /// JasperReports' default `splitType="Stretch"`, prints what fits and continues the rest
    /// on the following pages. Whether it prints at all.
    fn print_body_band(&mut self, band: &Band, mode: Values) -> Result<bool> {
        self.in_column = true;
        let result = self.print_body_band_in_column(band, mode);
        self.in_column = false;
        if matches!(result, Ok(true)) {
            self.first_on_page = false;
            self.first_on_column = false;
        }
        result
    }

    /// [`Filler::print_body_band`], once the column is known: whether the band prints.
    fn print_body_band_in_column(&mut self, band: &Band, mode: Values) -> Result<bool> {
        let mut charged = 0;
        let Some(mut first) = self.once(&mut charged, |f| f.layout(band, mode))? else { return Ok(false) };
        if self.flow.is_some() {
            self.flow_footer(mode)?;
            if self.flow_break(first.height, mode)? {
                match self.once(&mut charged, |f| f.layout(band, mode))? {
                    Some(again) => first = again,
                    None => return Ok(false),
                }
            }
        }
        self.next_strip(&first)?;
        let mut elements: Vec<Element> = band.elements.clone();
        let mut design_h = band.height;
        let mut layout = Some(first);
        let mut asks_again = false;
        loop {
            let space = self.body_limit() - self.offset_y;
            let full = match layout.take() {
                Some(l) => l,
                None => self.once(&mut charged, |f| f.layout_if_fits(&elements, design_h, mode, space))?,
            };
            if full.fits(space) {
                let (y, h) = (self.offset_y, full.height);
                self.emit_body(full, y, band);
                self.offset_y += h;
                self.page_has_content = true;
                self.ended_old = mode == Values::Old;
                return Ok(true);
            }
            // JasperReports moves the band to the next column or page when its break height does
            // not fit (a fresh page has more room only when something is above it here, or on
            // the first page of a subreport filled a page at a time, see
            // `moves_on_from_empty`), and a band with splitType="Prevent" that would split unless
            // it is the first band of the column (JRFillBand.isSplitTypePreventInhibited: the
            // title and the headers are not bands of the column).
            let need = match band.split_type {
                SplitType::Immediate => elements.iter().map(|e| e.y + e.height).fold(design_h, f32::min),
                _ => design_h,
            };
            let moves_on = self.moves_on_from_empty();
            let no_room = (self.page_used() || moves_on) && need > space + 1e-3 && !self.kept.split_here;
            let may_split = !(no_room
                || ((self.page_has_content || moves_on) && band.split_type == SplitType::Prevent)
                || self.kept.moves_whole());
            if !may_split {
                self.in_column = false;
                self.band_moves_on(mode, no_room)?;
                self.in_column = true;
                continue;
            }
            let limit = self.body_limit();
            let space = self.band_space(limit);
            let part = self.cut(&mut charged, &elements, design_h, mode, space)?;
            asks_again |= part.asks_again;
            // JasperReports does not leave the page for the space left under a break, unless an
            // element asks for room again (`JRVerticalFiller.fillColumnBand`).
            // (A band taller than the page, which JasperReports refuses, leaves no empty page.)
            let spills = part.rest.is_some() && asks_again && band.height <= limit - self.column_top + 1e-3;
            let mut rest = part.rest.clone().unwrap_or_default();
            if rest.iter().all(is_break) {
                rest.clear();
            }
            let keep_top = part.rest_reprints;
            if part.stuck() && !part.has_break && !self.page_used() {
                // Nothing fits even on an empty page: print it whole rather than loop forever.
                let full = self.whole(&mut charged, full, &elements, design_h, mode)?;
                let (y, h) = (self.offset_y, full.height);
                self.emit_body(full, y, band);
                self.offset_y += h;
                self.page_has_content = true;
                self.ended_old = mode == Values::Old;
                return Ok(true);
            }
            let ends_columns = part.page_break;
            let y = self.offset_y;
            self.emit_body(part, y, band);
            self.offset_y = self.body_limit();
            if ends_columns {
                // The page ends in the last column, whose footer it prints (JRFillBreak.prepare).
                self.column = self.report.column_count.max(1) - 1;
            }
            self.page_has_content = true;
            self.ended_old = mode == Values::Old;
            if rest.is_empty() && !spills {
                // The band is finished: what was left of it was only design height (a band
                // taller than the page whose last element is a split frame), and breaking
                // here would leave an empty page behind. The page ends when what follows
                // needs a new one, or at the end of the report.
                return Ok(true);
            }
            self.in_column = false;
            // Part of the band is on this page: its record counts in this page's footers,
            // and not again in the next page's or column's.
            self.split_carry = true;
            let moved = self.column_break(mode);
            self.split_carry = false;
            moved?;
            self.in_column = true;
            if rest.is_empty() {
                // The band ends here, with nothing left to print: the page is its own all the same.
                self.page_has_content = true;
                return Ok(true);
            }
            elements = rest;
            let moved = if keep_top { 0.0 } else { move_to_top(&mut elements) };
            design_h = (design_h - moved).max(0.0);
        }
    }

    /// Where a page or column ends between the footer of a group that ended and the header of
    /// the group that starts after it, the texts evaluated with the group that ended, the
    /// page's and column's footers' among them, take its values (JasperReports'
    /// `resolveGroupBoundElements` at a page or column break).
    fn resolve_ended_groups(&mut self, mode: Values) -> Result<()> {
        let Some(from) = self.rupture else { return Ok(()) };
        let r = self.report;
        let ended: Vec<&str> = r.groups[from..]
            .iter()
            .zip(&self.footer_printed[from..])
            .filter(|(_, &printed)| printed)
            .map(|(g, _)| g.name.as_str())
            .collect();
        if ended.is_empty() || !self.pending.iter().any(|p| p.text.time == EvaluationTime::Group || p.text.auto.is_some()) {
            return Ok(());
        }
        self.resolve_pending(|t| t.time == EvaluationTime::Group && t.group.as_deref().is_some_and(|g| ended.contains(&g)), mode)
    }

    /// The values a page or column that ends before a band printed with `mode` ends with:
    /// those of the record before after group footers, as JasperReports' `fillColumnBand`,
    /// `fillDetail` and `fillGroupHeader` choose them.
    fn break_values(&self, mode: Values) -> Values {
        match mode {
            Values::Old => Values::Old,
            _ if self.ended_old => Values::Old,
            Values::Estimated => Values::Committed,
            m => m,
        }
    }

    /// Ends the column (or page) before a band printed with `mode`, which goes on the next one:
    /// for want of `room` for its designed height, or because it would be split there. A
    /// record's variables count it once its first detail band has found that room
    /// (`JRVerticalFiller.fillDetail` and `fillColumnBand`): a page that ends after that counts
    /// it, and when that band is the one that moves, the page it goes to counts it again.
    fn band_moves_on(&mut self, mode: Values, room: bool) -> Result<()> {
        let ended = match mode {
            Values::Estimated if self.record_started || !(room || self.ended_old) => Values::Estimated,
            // The last groups' footers (`fillGroupFooter`; their headers look for room before).
            Values::Committed if room => Values::Committed,
            _ => self.break_values(mode),
        };
        self.split_carry = self.record_started && mode == Values::Estimated;
        let moved = self.column_break_to(ended, mode);
        self.split_carry = false;
        moved
    }

    fn resolve_pending(&mut self, pred: impl Fn(&DeferredText) -> bool, mode: Values) -> Result<()> {
        // Elements with evaluationTime="Auto" take from this moment the variables that belong
        // to it, and are ready when they have them all.
        if self.pending.iter().any(|p| p.text.auto.is_some()) {
            let now = self.ctx_vars(mode).to_vec();
            for p in &mut self.pending {
                let Some(mut auto) = p.text.auto.take() else { continue };
                let mut still = Vec::new();
                for (time, group, indexes) in std::mem::take(&mut auto.waits) {
                    p.text.time = time;
                    p.text.group = group;
                    if pred(&p.text) {
                        for i in indexes {
                            auto.vars[i] = now[i].clone();
                        }
                    } else {
                        still.push((time, p.text.group.take(), indexes));
                    }
                }
                auto.waits = still;
                p.text.time = EvaluationTime::Auto;
                p.text.group = None;
                p.text.auto = Some(auto);
            }
        }
        let pred = |d: &DeferredText| match (&d.what, &d.auto) {
            // A table's or subreport's own: ready when its content has ended.
            (Deferred::Content(c), _) => c.settle.settled() || pred(d),
            (_, Some(auto)) => auto.waits.is_empty(),
            (_, None) => pred(d),
        };
        let mut ready = Vec::new();
        if self.pending.iter().any(|p| pred(&p.text)) {
            let (hit, rest): (Vec<Pending>, Vec<Pending>) =
                std::mem::take(&mut self.pending).into_iter().partition(|p| pred(&p.text));
            self.pending = rest;
            ready = hit;
        }
        if self.pending_final.first().is_some_and(|p| pred(&p.text)) {
            ready.append(&mut self.pending_final);
        }
        if ready.is_empty() {
            return Ok(());
        }
        self.held = false;
        let record = self.rows.record(mode);
        let vars = self.ctx_vars(mode).to_vec();
        // The strips of a report without pagination are one page.
        let one = self.strips.is_some();
        let total_pages = if one { 1 } else { (self.page_base + self.pages.len()) as i32 };
        for p in ready {
            let page = if one { 0 } else { p.page as i32 };
            let (record, vars) = match &p.text.auto {
                Some(auto) => (auto.record.as_ref(), &auto.vars),
                None => (record, &vars),
            };
            let ctx = Ctx {
                record,
                report: self.report,
                params: &self.params,
                vars,
                var_index: &self.var_index,
                page_number: self.page_number,
                column_number: self.column as i32 + 1,
                // A subreport's pages are not the master's: its master values stay null.
                master: (p.text.group.as_deref() == Some(MASTER_EVALUATION) && self.flow.is_none()).then(|| {
                    book::master_pages(&self.params).map_or((page + 1, total_pages), |(first, total)| (first + page + 1, total))
                }),
            };
            let d = &p.text;
            let mut item = match &d.what {
                Deferred::Text(_) if d.styled.is_some() => {
                    let (mut el, part) = d.styled.as_deref().cloned().unwrap_or_else(|| unreachable!());
                    if let Some(styled) = later_style(&el).cloned() {
                        apply_style_properties(&mut el, &styled, 0, part, &ctx, &self.env, self.fonts)?;
                    }
                    self.fonts.enter_paragraph(&el);
                    let ElementKind::Text(te) = &el.kind else { unreachable!("a deferred text is a text element") };
                    let back = (el.mode == Mode::Opaque).then_some(el.backcolor);
                    match part {
                        StyledPart::Background => match back {
                            Some(fill) => PrintItem::Rect {
                                x: d.x,
                                y: d.y,
                                w: d.w,
                                h: d.h,
                                fill: Some(fill),
                                stroke: None,
                                radius: 0.0,
                                path: false,
                            },
                            None => PrintItem::Group(Vec::new()),
                        },
                        StyledPart::Text => {
                            let value = text_value_full(&te.content, &ctx, &self.env)?;
                            if self.images.skip_cells && te.field.is_none() {
                                text_item(self.fonts, te, el.forecolor, d.x, d.y, d.w, d.h, &value.text, true).0
                            } else {
                                let (item, printed) =
                                    text_item_with_cell(self.fonts, te, el.forecolor, d.x, d.y, d.w, d.h, &value.text);
                                let item = tagged(
                                    cell_item(self.fonts, te, el.forecolor, back, d.x, d.y, d.w, d.h, &value, item, printed),
                                    d.tag,
                                );
                                hinted(item, d.hints.as_deref(), &ctx, &self.env)?
                            }
                        }
                        StyledPart::Borders => {
                            let mut lines = Vec::new();
                            box_items(&te.boxed, d.x, d.y, d.w, d.h, &mut lines);
                            PrintItem::Group(lines.into_iter().map(|l| l.item).collect())
                        }
                    }
                }
                Deferred::Text(te) => {
                    self.fonts.enter_text_paragraph(te, d.paragraph.clone());
                    let value = text_value_full(&te.content, &ctx, &self.env)?;
                    if self.images.skip_cells && te.field.is_none() {
                        text_item(self.fonts, te, d.forecolor, d.x, d.y, d.w, d.h, &value.text, true).0
                    } else {
                        let (item, printed) = text_item_with_cell(self.fonts, te, d.forecolor, d.x, d.y, d.w, d.h, &value.text);
                        let item = tagged(
                            cell_item(self.fonts, te, d.forecolor, d.back, d.x, d.y, d.w, d.h, &value, item, printed),
                            d.tag,
                        );
                        hinted(item, d.hints.as_deref(), &ctx, &self.env)?
                    }
                }
                Deferred::Content(c) => {
                    let mut item = c.settle.item(c.key).unwrap_or_else(|| c.printed.clone());
                    translate(&mut item, d.x - c.at.0, d.y - c.at.1);
                    item
                }
                Deferred::Chart(ch) => match &ch.dataset.run {
                    Some(run) => {
                        PrintItem::Group(chart_over_run(ch, run, &ctx, &self.env, self.fonts, self.images, d.x, d.y, d.w, d.h)?)
                    }
                    None => {
                        let texts = chart_texts(ch, &ctx, &self.env)?;
                        let alt = chart_alt(ch, &ctx, &self.env)?;
                        PrintItem::Group(crate::chart::render_described(
                            ch,
                            &self.chart_data,
                            &texts,
                            alt.as_deref(),
                            self.fonts,
                            self.env.locale,
                            d.x,
                            d.y,
                            d.w,
                            d.h,
                        ))
                    }
                },
            };
            if d.data {
                crate::print::mark_data(&mut item);
            }
            if p.page >= self.page_base {
                self.pages[p.page - self.page_base].items[p.item] = item;
            } else if let Some(sink) = self.sink.as_deref_mut() {
                sink.late(p.page, item, self.fonts)?;
            }
        }
        Ok(())
    }

    fn group_footers(&mut self, from: usize, mode: Values) -> Result<()> {
        let r = self.report;
        let orphans = self.orphan_level(from);
        for (gi, g) in r.groups.iter().enumerate().skip(from).rev() {
            self.increment_charts(|i| matches!(i, crate::chart::Increment::Group(n) if *n == g.name), mode)?;
            // A table's last column footer goes only under its last rows.
            let alone = self.sub.is_some() && g.name == crate::table::LAST_COLUMN_FOOTER && !self.detail_on_page;
            if alone {
                self.end_kept_group(gi);
            } else if self.keeps_rows() {
                self.print_kept_footer(gi, orphans, mode)?;
            } else {
                for b in &g.footer {
                    self.print_body_band(b, mode)?;
                }
            }
            (self.new_page, self.new_column) = (false, false);
            self.header_printed[gi] = false;
            self.footer_printed[gi] = true;
            let name = g.name.clone();
            self.resolve_pending(|t| t.time == EvaluationTime::Group && t.group.as_deref() == Some(name.as_str()), mode)?;
        }
        if self.keeps_rows() {
            // The groups that end while there are rows end with the values of the one before.
            self.end_kept_footers(mode != Values::Old);
        }
        Ok(())
    }

    fn group_headers(&mut self, from: usize) -> Result<()> {
        let r = self.report;
        for (gi, g) in r.groups.iter().enumerate().skip(from) {
            self.starting_group = Some(gi);
            let ended = self.break_values(Values::Committed);
            let resets = self.kept.setting(gi).reset_page_number;
            // Not in a report that ignores pagination (JRBaseFiller.setIgnorePagination).
            let paged = self.breaks().on;
            if paged && (g.start_new_page || resets) && !self.new_page {
                self.reset_page_number = resets;
                self.page_break_to(ended, Values::Committed)?;
            } else if paged && g.start_new_column && !self.new_column {
                self.column_break_to(ended, Values::Committed)?;
            }
            let mut first = true;
            for (i, b) in g.header.iter().enumerate() {
                // A band of the header that does not fit goes to the next page before the group
                // starts (JRVerticalFiller.fillGroupHeader): that page ends with the group that
                // ended. So does the first when there is less room than the group asks for.
                let prints = self.band_prints(b, Values::Committed)?;
                if prints {
                    let least = if first { g.min_height_to_start_new_page } else { 0.0 };
                    if least > 0.0 && paged && self.page_used() {
                        self.needs_room(least);
                    }
                    self.make_room(break_height(b).max(least), Values::Committed)?;
                }
                if i == 0 {
                    self.footer_printed[gi] = false;
                    self.keep_starts(gi);
                }
                self.keep_group(gi);
                if prints {
                    self.print_body_band(b, Values::Committed)?;
                    first = false;
                }
            }
            if g.header.is_empty() {
                self.keep_starts(gi);
                self.keep_group(gi);
            }
            self.footer_printed[gi] = false;
            self.header_printed[gi] = true;
        }
        self.starting_group = None;
        Ok(())
    }

    /// Index of the outermost group whose value changes with the current record.
    fn group_rupture(&mut self) -> Result<Option<usize>> {
        if self.groups_read_variables {
            return self.group_rupture_with_variables();
        }
        let rec = self.rows.current();
        let mut first = None;
        let groups = &self.report.groups;
        for (gi, group) in groups.iter().enumerate() {
            let v = match &group.expression {
                Some(e) => self.eval_with(e, &self.committed, rec)?,
                None => Value::Null,
            };
            let changed = match &self.group_values[gi] {
                None => true,
                Some(prev) => !prev.java_equals(&v),
            };
            if changed && first.is_none() {
                first = Some(gi);
            }
            self.group_values[gi] = Some(v);
        }
        Ok(first)
    }

    /// The same question when a group expression reads variables, asked the way JasperReports
    /// asks it (`JRCalculator.estimateGroupRuptures`), because the answer depends on it:
    ///
    /// 1. each group on its own: does its expression say something else for this row, with
    ///    the variables as the row would leave them, than for the row before, with the
    ///    variables as that row left them?
    /// 2. variables that move once per group (`incrementType="Group"`) take their step if
    ///    their group changes, and the variables are worked out again;
    /// 3. the groups in order, with those values: the first that changes takes the ones
    ///    inside it along.
    fn group_rupture_with_variables(&mut self) -> Result<Option<usize>> {
        let r = self.report;
        let first_row = self.group_values.iter().any(|v| v.is_none());
        let changes = |f: &Filler, with_row: &[VarState], group: &Group| -> Result<(bool, Value)> {
            let Some(e) = &group.expression else { return Ok((false, Value::Null)) };
            let new = f.eval_with(e, with_row, f.rows.current())?;
            // The first row starts every group: there is no row before to ask about.
            if first_row {
                return Ok((true, new));
            }
            let old = f.eval_with(e, &f.committed, f.rows.record(Values::Old))?;
            Ok((!old.java_equals(&new), new))
        };
        let with_row = self.calculate(&self.committed)?;
        let mut moved = false;
        for group in &r.groups {
            if changes(self, &with_row, group)?.0 {
                for i in 0..self.defs.len() {
                    if self.stepped[i].is_some() && matches!(&self.defs[i].increment, ResetType::Group(g) if *g == group.name) {
                        self.stepped[i] = Some(self.committed[i].clone());
                        moved = true;
                    }
                }
            }
        }
        let with_row = if moved { self.calculate(&self.committed)? } else { with_row };
        let mut first = None;
        for (gi, group) in r.groups.iter().enumerate() {
            let (changed, value) = changes(self, &with_row, group)?;
            if changed && first.is_none() {
                first = Some(gi);
            }
            self.group_values[gi] = Some(value);
        }
        Ok(first)
    }

    fn run(&mut self) -> Result<()> {
        let r = self.report;
        let no_data = !self.first_row()?;
        if no_data {
            match r.when_no_data {
                WhenNoData::NoPages => return Ok(()),
                WhenNoData::BlankPage => {
                    self.pages.push(PrintPage::default());
                    return Ok(());
                }
                WhenNoData::NoDataSection => {
                    self.new_page()?;
                    if let Some(b) = &r.no_data {
                        self.print_title(b)?;
                    }
                    return Ok(());
                }
                WhenNoData::AllSectionsNoDetail => {}
            }
        }

        self.reset_where(|_| true)?;
        self.new_page()?;
        if let Some(t) = &r.title {
            self.print_title(t)?;
            if r.title_new_page {
                self.footers_done = true;
                self.new_page()?;
            }
        }
        self.page_headers()?;

        let mut idx = 0usize;
        let mut more = !no_data;
        while more {
            self.rupture = self.group_rupture()?;
            if let Some(gi) = self.rupture {
                if self.row_ends(gi, idx > 0)? {
                    self.end_row();
                }
                if idx > 0 {
                    self.group_footers(gi, Values::Old)?;
                }
                let groups: Vec<String> = r.groups[gi..].iter().map(|g| g.name.clone()).collect();
                self.changed_groups = groups.clone();
                // The first row starts every group, and every variable has just started with
                // the report: starting them again would run their initial values twice (a
                // group number kept as `$V{N} == null ? 1 : $V{N} + 1` would begin at 2).
                if idx > 0 {
                    self.old_vars = Some(self.committed.clone());
                    self.reset_where(|rt| matches!(rt, ResetType::Group(g) if groups.contains(g)))?;
                }
                self.group_headers(gi)?;
            }
            self.estimated = Some(self.calculate(&self.committed.clone())?);
            self.returned.clear();
            self.take_row();
            self.increment_charts(|i| *i == crate::chart::Increment::Record, Values::Estimated)?;
            if r.horizontal {
                self.print_detail_across()?;
            } else {
                if self.keeps_rows() {
                    self.print_kept_detail()?;
                } else {
                    for band in &r.detail {
                        self.record_started |= self.print_body_band(band, Values::Estimated)?;
                    }
                }
                self.detail_on_page = self.record_started;
                self.record_started = false;
            }
            (self.new_page, self.new_column) = (false, false);
            self.changed_groups.clear();
            self.old_vars = None;
            let before = self.estimated.take().map(|est| std::mem::replace(&mut self.committed, est));
            idx += 1;
            if idx % 256 == 0 {
                check_time(self.images)?;
            }
            more = self.next_row()?;
            // Nothing of the new record is printed yet: a page that ends now ends with the one
            // before it (JRBaseFiller.next).
            self.ended_old = true;
            if !more {
                // What a page that ends before anything of the last groups' footers is on it ends
                // with: the values before the last record, as `next` leaves them.
                self.old_vars = before;
            }
        }

        // End of data: closing group footers see the last record.
        self.end_row();
        if !no_data {
            self.group_footers(0, Values::Committed)?;
        } else if r.when_no_data == WhenNoData::AllSectionsNoDetail && !r.groups.is_empty() {
            // Without rows, every section but the detail prints once: the groups' headers
            // and footers too, with nothing in their fields.
            self.group_headers(0)?;
            self.group_footers(0, Values::Committed)?;
        }
        self.finish()
    }

    /// Reads every row and calculates the variables with each, as [`Filler::run`] does, but
    /// prints nothing: the rows and variables a crosstab over a subdataset takes in.
    fn take_rows(&mut self) -> Result<()> {
        let mut more = self.first_row()?;
        while more {
            self.calculate_row()?;
            self.take_row();
            if self.rows.count % 256 == 0 {
                check_time(self.images)?;
            }
            more = self.next_row()?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        let r = self.report;
        self.increment_charts(|i| *i == crate::chart::Increment::Report, Values::Committed)?;
        // Without pagination the summary goes right under the content, as in a subreport.
        if self.flow.is_none() && self.strips.is_none() {
            self.summary_paged()?;
            return self.resolve_pending(|_| true, Values::Committed);
        }
        match &r.summary {
            None => self.page_footers(true, Values::Committed)?,
            // Subreport mode has one page, which never ends.
            Some(summary) => {
                let mut charged = 0;
                if let Some(mut l) = self.once(&mut charged, |f| f.layout(summary, Values::Committed))? {
                    if self.flow.is_some() {
                        self.flow_footer(Values::Committed)?;
                        let broke = self.flow_break(l.height, Values::Committed)?;
                        if self.summary_alone {
                            self.flow_page_start();
                            if broke {
                                return self.flow_summary_alone(summary, &mut charged);
                            }
                        }
                        if broke {
                            if let Some(again) = self.once(&mut charged, |f| f.layout(summary, Values::Committed))? {
                                l = again;
                            }
                        }
                    }
                    self.next_strip(&l)?;
                    let (y, h) = (self.offset_y, l.height);
                    self.emit(l, y);
                    self.offset_y += h;
                }
                self.page_footers(true, Values::Committed)?;
            }
        }
        self.resolve_pending(|_| true, Values::Committed)
    }

    /// In subreport mode, before the summary: a mark (a segment that is both a header and a
    /// footer, empty) where a page of the summary alone starts if the content is cut right
    /// there. The page and column headers are not printed again on it (see
    /// [`ContentRest::after`]).
    fn flow_page_start(&mut self) {
        let local = self.pages.len() - 1;
        let at = self.pages[local].items.len();
        let y = self.offset_y;
        let last_footer = self.report.last_page_footer.is_some();
        if let Some(marks) = &mut self.flow {
            if last_footer {
                // The page before ends with the last page footer, which is empty.
                marks.push(FlowMark { y, height: 0.0, items: at..at, header: false, footer: true });
            }
            marks.push(FlowMark { y, height: 0.0, items: at..at, header: true, footer: true });
        }
    }

    /// In a subreport, the summary on a page of its own, where the page breaks right before it
    /// (JasperReports' `fillSummaryNoLastFooterNewPage`: the column and page footers ended the
    /// page before): no column header above it or column footer under it, and the page header
    /// and the page footer only with `isSummaryWithPageHeaderAndFooter`, the page footer right
    /// under the summary, as a subreport's floats.
    fn flow_summary_alone(&mut self, summary: &Band, charged: &mut usize) -> Result<()> {
        let r = self.report;
        let mode = Values::Committed;
        let bands = r.summary_with_page_header_and_footer;
        if let Some(b) = r.page_header.as_ref().filter(|_| bands) {
            self.print_band_at_offset(b, mode)?;
        }
        if let Some(l) = self.once(charged, |f| f.layout(summary, mode))? {
            let (y, h) = (self.offset_y, l.height);
            self.emit(l, y);
            self.offset_y += h;
        }
        self.footers_done = true;
        if bands {
            self.increment_charts(|i| *i == crate::chart::Increment::Page, mode)?;
            if let Some(pf) = &r.page_footer {
                if let Some(l) = self.layout_footer(pf, mode)? {
                    let (y, h) = (self.offset_y, l.height);
                    self.emit(l, y);
                    self.offset_y += h;
                }
            }
            self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode)?;
        }
        self.resolve_pending(|_| true, mode)
    }

    /// The summary of a report filled a page at a time, and the column and page footers of the
    /// pages it is on, placed as JasperReports does (`JRVerticalFiller.fillSummary`): without a
    /// last page footer, on the page the body ends on when its break height fits above the
    /// column and page footers (`fillSummaryNoLastFooterSamePage`), else from the next page
    /// (`fillSummaryNoLastFooterNewPage`). With one, `fillSummaryWithLastFooterNoPageBands`
    /// keeps it on the body's page when it fits above the column footer and the last page
    /// footer; when it only fits above the page footer it stays, and the last page footer goes
    /// on a page of its own, with the page and column headers; otherwise the last page footer
    /// ends the body's page and the summary starts the next one (or, where that footer does not
    /// fit, the body's page takes the page footer and the next page has the page header and the
    /// last page footer). With `isSummaryWithPageHeaderAndFooter`
    /// (`fillSummaryWithLastFooterAndPageBands`), the pages before the summary's last take the
    /// page footer and the last one the last page footer, on a page of its own with the page
    /// header where the summary ends too low for it. The pages a summary goes on over
    /// (`fillSummaryOverflow`) have the page header and footer only with
    /// `isSummaryWithPageHeaderAndFooter`, and never the column header or footer.
    fn summary_paged(&mut self) -> Result<()> {
        let r = self.report;
        let summary = r.summary.as_ref();
        let printed = match summary {
            Some(band) => self.band_prints(band, Values::Committed)?,
            None => false,
        };
        let mut rest = SummaryRest {
            elements: summary.filter(|_| printed).map(|b| b.elements.clone()).unwrap_or_default(),
            design_h: summary.map_or(0.0, |b| b.height),
            first: true,
            done: !printed,
            prevent: summary.is_some_and(|b| b.split_type == SplitType::Prevent),
        };
        let charged = &mut 0;
        // JasperReports' break height: where a summary with splitType="Immediate" may start (its
        // first element fits), else its own height; none without a summary.
        let break_height = summary.map_or(0.0, |b| match b.split_type {
            SplitType::Immediate => b.elements.iter().map(|e| e.y + e.height).fold(b.height, f32::min),
            _ => b.height,
        });
        let y = self.offset_y;
        let (body, last_body) = (self.column_footer_top(false), self.column_footer_top(true));
        let fits = |top: f32| break_height <= top - y + 1e-3;
        let here = !r.summary_new_page && self.column == 0;
        let bands = r.summary_with_page_header_and_footer;
        let pf_h = if bands { r.page_footer.as_ref().map_or(0.0, |b| b.height) } else { 0.0 };
        // The room for the summary on a page of its own.
        let alone = |f: &Self| f.page_height() - r.margins.bottom - f.offset_y - pf_h;
        if r.last_page_footer.is_none() {
            if here && fits(body) {
                let moved = if printed {
                    // The groups' footers that go at the bottom take the room left.
                    self.summary_under_footers(body);
                    self.summary_fill(&mut rest, body - self.offset_y, true, charged)?
                } else {
                    Some(false)
                };
                self.summary_column_footer(false)?;
                self.summary_page_footer(false)?;
                // `None`: it does not fit and may not split, and starts on the next page.
                let over = moved.unwrap_or(true);
                self.summary_overflow(&mut rest, over, false, charged)?;
            } else {
                self.summary_column_footer(false)?;
                self.summary_page_footer(false)?;
                if printed {
                    self.summary_page(bands)?;
                    let over = self.summary_fill(&mut rest, alone(self), false, charged)?.unwrap_or(true);
                    self.summary_overflow(&mut rest, over, false, charged)?;
                }
            }
        } else if bands {
            if here && fits(body) {
                if !printed {
                    // JasperReports 7.1.1 ends the page first when the last page footer would
                    // cover the body (6.20.6 prints it over).
                    if y > last_body + 1e-3 {
                        self.summary_page_break()?;
                    }
                    self.summary_column_footer(true)?;
                    self.summary_page_footer(true)?;
                } else {
                    self.summary_under_footers(body);
                    match self.summary_fill(&mut rest, body - self.offset_y, true, charged)? {
                        None => {
                            self.summary_column_footer(false)?;
                            self.summary_page_footer(false)?;
                            self.summary_page(true)?;
                            let over = self.summary_fill(&mut rest, alone(self), false, charged)?.unwrap_or(true);
                            self.summary_overflow(&mut rest, over, false, charged)?;
                        }
                        Some(over) => {
                            let last = !over && self.offset_y <= last_body + 1e-3;
                            self.summary_column_footer(last)?;
                            self.summary_overflow(&mut rest, over, last, charged)?;
                        }
                    }
                }
            } else if self.column == 0 && y <= last_body + 1e-3 && !printed {
                self.summary_column_footer(true)?;
                self.summary_page_footer(true)?;
            } else {
                self.summary_column_footer(false)?;
                self.summary_page_footer(false)?;
                self.summary_page(true)?;
                let over = printed && self.summary_fill(&mut rest, alone(self), false, charged)?.unwrap_or(true);
                self.summary_overflow(&mut rest, over, false, charged)?;
            }
        } else if here && fits(last_body) {
            let moved = if printed {
                self.summary_under_footers(last_body);
                self.summary_fill(&mut rest, last_body - self.offset_y, true, charged)?
            } else {
                Some(false)
            };
            self.summary_column_footer(true)?;
            self.summary_page_footer(true)?;
            let over = match moved {
                None => {
                    self.summary_page(false)?;
                    self.summary_fill(&mut rest, alone(self), false, charged)?.unwrap_or(true)
                }
                Some(over) => over,
            };
            self.summary_overflow(&mut rest, over, true, charged)?;
        } else if here && fits(body) {
            // It fits above the page footer, not above the last page footer.
            if !printed {
                if y > last_body + 1e-3 {
                    self.summary_page_break()?;
                }
                self.summary_column_footer(true)?;
                self.summary_page_footer(true)?;
                return Ok(());
            }
            self.summary_under_footers(body);
            let y = self.offset_y;
            let over = match self.summary_fill(&mut rest, body - y, true, charged)? {
                None if y <= last_body + 1e-3 => {
                    self.summary_column_footer(true)?;
                    self.summary_page_footer(true)?;
                    self.summary_page(false)?;
                    self.summary_fill(&mut rest, alone(self), false, charged)?.unwrap_or(true)
                }
                None => {
                    self.summary_page_break()?;
                    let over = self.summary_fill(&mut rest, last_body - self.offset_y, false, charged)?.unwrap_or(true);
                    self.summary_column_footer(true)?;
                    self.summary_page_footer(true)?;
                    over
                }
                Some(over) => {
                    self.summary_page_break()?;
                    let over = over && self.summary_fill(&mut rest, last_body - self.offset_y, false, charged)?.unwrap_or(true);
                    self.summary_column_footer(true)?;
                    self.summary_page_footer(true)?;
                    over
                }
            };
            self.summary_overflow(&mut rest, over, true, charged)?;
        } else if self.column == 0 && y <= last_body + 1e-3 {
            self.summary_column_footer(true)?;
            self.summary_page_footer(true)?;
            if printed {
                self.summary_page(false)?;
                let over = self.summary_fill(&mut rest, alone(self), false, charged)?.unwrap_or(true);
                self.summary_overflow(&mut rest, over, true, charged)?;
            }
        } else {
            // The last page footer does not fit under the body: the body's page takes the page
            // footer, and the next one the page header and the last page footer, without the
            // column footer.
            self.summary_column_footer(false)?;
            self.summary_page_footer(false)?;
            self.summary_page(true)?;
            if r.summary_new_page {
                self.summary_page_footer(true)?;
                if printed {
                    self.summary_page(false)?;
                    let over = self.summary_fill(&mut rest, alone(self), false, charged)?.unwrap_or(true);
                    self.summary_overflow(&mut rest, over, true, charged)?;
                }
            } else {
                let over = printed && self.summary_fill(&mut rest, last_body - self.offset_y, false, charged)?.unwrap_or(true);
                self.summary_page_footer(true)?;
                self.summary_overflow(&mut rest, over, true, charged)?;
            }
        }
        Ok(())
    }

    /// Where the column footer starts on the page (JRVerticalFiller's `columnFooterOffsetY`),
    /// above the page footer, or with `last` above the last page footer (none: the bottom
    /// margin, `lastPageColumnFooterOffsetY`).
    fn column_footer_top(&self, last: bool) -> f32 {
        let r = self.report;
        let footer = if last { r.last_page_footer.as_ref() } else { r.page_footer.as_ref() };
        self.page_height()
            - r.margins.bottom
            - footer.map_or(0.0, |b| b.height)
            - r.column_footer.as_ref().map_or(0.0, |b| b.height)
    }

    /// Prints what of the summary fits in `space` points under the current position
    /// (JRFillBand.fill, then fillBand): `Some(true)` when part of it goes on after it
    /// (willOverflow), `Some(false)` when it is all printed. With `may_move`, a summary with
    /// splitType="Prevent" that does not fit and is not at the top of the page prints nothing
    /// and gives `None`: it moves on whole.
    fn summary_fill(&mut self, rest: &mut SummaryRest, space: f32, may_move: bool, charged: &mut usize) -> Result<Option<bool>> {
        if rest.done {
            return Ok(Some(false));
        }
        let mode = Values::Committed;
        let full = self.once(charged, |f| f.layout_if_fits(&rest.elements, rest.design_h, mode, space))?;
        if full.fits(space) {
            let (y, h) = (self.offset_y, full.height);
            self.emit(full, y);
            self.offset_y += h;
            self.page_has_content = true;
            rest.done = true;
            return Ok(Some(false));
        }
        if may_move && rest.first && rest.prevent && self.page_has_content {
            return Ok(None);
        }
        let space = if space.is_finite() { space } else { self.band_space(space) };
        let part = self.cut(charged, &rest.elements, rest.design_h, mode, space)?;
        if part.stuck() && !part.has_break && !self.page_has_content {
            // Nothing fits even on an empty page: print it whole rather than loop forever.
            let full = self.whole(charged, full, &rest.elements, rest.design_h, mode)?;
            let (y, h) = (self.offset_y, full.height);
            self.emit(full, y);
            self.offset_y += h;
            self.page_has_content = true;
            rest.done = true;
            return Ok(Some(false));
        }
        // Nothing below a break at the band's bottom, not even space: it does not go on.
        let goes_on = part.rest.is_some();
        let page_break = part.page_break;
        let mut next = part.rest.clone().unwrap_or_default();
        let keep_top = part.rest_reprints;
        let y = self.offset_y;
        self.emit(part, y);
        // A band that goes on takes all the room it was given.
        self.offset_y = y + space;
        self.page_has_content = true;
        if page_break {
            self.column = self.report.column_count.max(1) - 1;
        }
        rest.first = false;
        let moved = if keep_top { 0.0 } else { move_to_top(&mut next) };
        rest.design_h = (rest.design_h - moved).max(0.0);
        // What was left was only design height: the next page has nothing of it.
        rest.done = next.is_empty();
        rest.elements = next;
        Ok(Some(goes_on))
    }

    /// The column footer where the summary's page ends (fillColumnFooter): above the page
    /// footer, or the last page footer with `last`, or right under the content when it floats.
    /// What follows goes under it.
    fn summary_column_footer(&mut self, last: bool) -> Result<()> {
        let r = self.report;
        let end = self.offset_y;
        let pf_h = self.page_footer_band(last).map_or(0.0, |b| b.height);
        if r.horizontal {
            for c in 0..r.column_count.max(1) {
                self.column = c;
                self.column_footer(Values::Committed, pf_h)?;
            }
            self.column = 0;
        } else {
            self.column_footer(Values::Committed, pf_h)?;
        }
        let top = match &self.sub {
            _ if r.float_column_footer => end,
            Some(s) => s.columns_bottom,
            None => self.column_footer_top(last),
        };
        self.offset_y = top + r.column_footer.as_ref().map_or(0.0, |b| b.height);
        Ok(())
    }

    /// The page footer of a page the summary is on (fillPageFooter), or the last page footer
    /// with `last` when there is one; the page's own values are known then.
    fn summary_page_footer(&mut self, last: bool) -> Result<()> {
        if self.footers_done {
            return Ok(());
        }
        self.footers_done = true;
        let mode = Values::Committed;
        self.increment_charts(|i| *i == crate::chart::Increment::Page, mode)?;
        let r = self.report;
        if let Some(pf) = self.page_footer_band(last) {
            if let Some(l) = self.layout_footer(pf, mode)? {
                let y = match &self.sub {
                    // In a subreport, right below the column footers, or the summary on a page of
                    // its own.
                    Some(s) if s.columns_bottom > 0.0 => s.footers_bottom.max(s.columns_bottom),
                    Some(_) => self.offset_y,
                    None => r.page_height - r.margins.bottom - pf.height,
                };
                self.emit(l, y);
            }
        }
        self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode)
    }

    /// A new page for the summary (addPage): the page before ends, with or without its page
    /// footer, and the new one has only the page header, with `header` (fillPageHeader), and
    /// never the column header.
    fn summary_page(&mut self, header: bool) -> Result<()> {
        if !self.footers_done {
            self.footers_done = true;
            let mode = Values::Committed;
            self.increment_charts(|i| *i == crate::chart::Increment::Page, mode)?;
            self.resolve_pending(|t| matches!(t.time, EvaluationTime::Page | EvaluationTime::Column), mode)?;
        }
        self.new_page()?;
        if let Some(b) = self.report.page_header.as_ref().filter(|_| header) {
            self.print_band_at_offset(b, Values::Committed)?;
        }
        self.column_top = self.offset_y;
        Ok(())
    }

    /// A page break before the last page footer (fillPageBreak, which does not print the
    /// groups' headers again): the column and page footers, then the page and column headers.
    fn summary_page_break(&mut self) -> Result<()> {
        self.summary_column_footer(false)?;
        self.summary_page_footer(false)?;
        self.new_page()?;
        let starting = self.starting_group.replace(0);
        let printed = self.page_headers();
        self.starting_group = starting;
        printed
    }

    /// The pages a summary goes on over (fillSummaryOverflow), after it printed what fits:
    /// `over` when some of it is left. They have the page header and footer only with
    /// `isSummaryWithPageHeaderAndFooter`, the page footer `last` chooses, and then the last
    /// page footer on the last one, on a page of its own when the summary ends too low for it.
    fn summary_overflow(&mut self, rest: &mut SummaryRest, mut over: bool, mut last: bool, charged: &mut usize) -> Result<()> {
        let r = self.report;
        let bands = r.summary_with_page_header_and_footer;
        let pf_h = if bands { r.page_footer.as_ref().map_or(0.0, |b| b.height) } else { 0.0 };
        while over {
            if bands {
                self.summary_page_footer(last)?;
            }
            self.summary_page(bands)?;
            let bottom = self.page_height() - r.margins.bottom;
            over = self.summary_fill(rest, bottom - self.offset_y - pf_h, false, charged)?.unwrap_or(true);
        }
        if bands {
            let bottom = self.page_height() - r.margins.bottom;
            if self.offset_y > bottom - r.last_page_footer.as_ref().map_or(0.0, |b| b.height) + 1e-3 {
                self.summary_page_footer(last)?;
                self.summary_page(true)?;
            }
            last |= r.last_page_footer.is_some();
            self.summary_page_footer(last)?;
        }
        self.footers_done = true;
        Ok(())
    }
}

/// What is left to print of a summary that goes on over pages (see `Filler::summary_paged`).
struct SummaryRest {
    /// Its elements still to print, moved up to the top, and its design height with them.
    elements: Vec<Element>,
    design_h: f32,
    /// Nothing of it is printed yet.
    first: bool,
    /// All of it is printed (or it does not print).
    done: bool,
    /// splitType="Prevent".
    prevent: bool,
}

/// Fills `report` with `records` and `params` into a print document.
pub fn fill(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
) -> Result<PrintDocument> {
    images.runs = 0;
    images.rows_read = 0;
    fonts.clear_paragraphs();
    images.skip_cells = false;
    images.deadline = None;
    if book::is_book(report) {
        return book::fill(report, records, params, fonts, images, env, Limits::default());
    }
    let mut filler = new_filler(report, Rows::from_slice(records, report), params, fonts, images, env)?;
    filler.run()?;
    Ok(filler.document())
}

/// Like [`fill`], with limits on what the render may use.
pub fn fill_slice(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    limits: Limits,
) -> Result<PrintDocument> {
    images.runs = 0;
    images.rows_read = 0;
    fonts.clear_paragraphs();
    images.skip_cells = false;
    images.deadline = limits.deadline();
    if book::is_book(report) {
        return book::fill(report, records, params, fonts, images, env, limits);
    }
    let mut filler = new_filler(report, Rows::from_slice(records, report), params, fonts, images, env)?;
    filler.limits = limits;
    filler.run()?;
    Ok(filler.document())
}

/// Like [`fill`], with rows that arrive one at a time and limits on what the render may use.
pub fn fill_rows(
    report: &Report,
    rows: RowIter,
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    limits: Limits,
) -> Result<PrintDocument> {
    images.runs = 0;
    images.rows_read = 0;
    fonts.clear_paragraphs();
    images.skip_cells = false;
    images.deadline = limits.deadline();
    if book::is_book(report) {
        let records = rows.collect::<Result<Vec<_>>>()?;
        return book::fill(report, &records, params, fonts, images, env, limits);
    }
    let mut filler = new_filler(report, Rows::new(rows, report), params, fonts, images, env)?;
    filler.limits = limits;
    filler.run()?;
    Ok(filler.document())
}

/// Fills `report` and hands each page to `sink` as soon as it is finished, so memory stays
/// flat however long the report is.
#[allow(clippy::too_many_arguments)]
pub fn fill_to(
    report: &Report,
    rows: RowIter,
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    limits: Limits,
    sink: &mut dyn PageSink,
) -> Result<FillStats> {
    images.runs = 0;
    images.rows_read = 0;
    fonts.clear_paragraphs();
    images.skip_cells = !sink.wants_cells();
    images.deadline = limits.deadline();
    if book::is_book(report) {
        // A book's parts come in the order they are filled, not where they go: its pages
        // are only all known at its end.
        let records = rows.collect::<Result<Vec<_>>>()?;
        let doc = book::fill(report, &records, params, fonts, images, env, limits)?;
        let pages = doc.pages.len();
        for page in doc.pages {
            sink.page(page, fonts)?;
        }
        return Ok(FillStats { pages, rows: records.len() });
    }
    let mut filler = new_filler(report, Rows::new(rows, report), params, fonts, images, env)?;
    filler.limits = limits;
    filler.sink = Some(sink);
    filler.run()?;
    filler.flush_pages(true)?;
    Ok(FillStats { pages: filler.page_base, rows: filler.rows.count })
}

/// Fills a report that ignores pagination: one page as tall as its content, handed to `sink` in
/// strips (see [`crate::pagination`]) so that memory stays flat however long it is. Gives what was
/// filled and the height of the page.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fill_unpaged_to(
    report: &Report,
    rows: RowIter,
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    limits: Limits,
    sink: &mut dyn PageSink,
) -> Result<(FillStats, f32)> {
    images.runs = 0;
    images.rows_read = 0;
    fonts.clear_paragraphs();
    images.skip_cells = !sink.wants_cells();
    images.deadline = limits.deadline();
    let open = crate::pagination::unpaged(report);
    let mut filler = new_filler(&open, Rows::new(rows, &open), params, fonts, images, env)?;
    filler.limits = limits;
    filler.strips = Some(Strips::default());
    filler.sink = Some(sink);
    filler.run()?;
    let height = filler.close_strips().unwrap_or_default();
    filler.flush_pages(true)?;
    Ok((FillStats { pages: filler.page_base.min(1), rows: filler.rows.count }, height))
}

/// Like [`fill_slice`], for a report that ignores pagination: a document of one page.
pub(crate) fn fill_unpaged(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    limits: Limits,
) -> Result<PrintDocument> {
    images.runs = 0;
    images.rows_read = 0;
    fonts.clear_paragraphs();
    images.skip_cells = false;
    images.deadline = limits.deadline();
    let open = crate::pagination::unpaged(report);
    let mut filler = new_filler(&open, Rows::from_slice(records, &open), params, fonts, images, env)?;
    filler.limits = limits;
    filler.strips = Some(Strips::default());
    filler.run()?;
    Ok(filler.document())
}

/// Whether an element of a band of `report` starts an Excel autofilter
/// ([`crate::office::XLS_AUTO_FILTER`]).
fn has_filter(report: &Report) -> bool {
    use crate::office::FilterEdge;
    fn any(elements: &[Element]) -> bool {
        elements.iter().any(|e| {
            let edge = e.hints.as_ref().and_then(|h| h.fixed.auto_filter);
            matches!(edge, Some(FilterEdge::Start | FilterEdge::Both))
                || matches!(&e.kind, ElementKind::Frame { children, .. } if any(children))
        })
    }
    let r = report;
    [&r.title, &r.page_header, &r.column_header]
        .into_iter()
        .flatten()
        .chain(r.groups.iter().flat_map(|g| &g.header))
        .chain(&r.detail)
        .any(|b| any(&b.elements))
}

/// Fills a subreport without pagination: its bands as segments, its final variables, its values
/// evaluated later and whether it has a break.
fn fill_flow(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    alone: bool,
) -> Result<Flowed> {
    let breaks = FlowBreaks { alone, ..FlowBreaks::default() };
    fill_flow_at(report, records, params, fonts, images, env, &breaks)
}

/// Fills a subreport without pagination, its page and column variables starting again where
/// the report it is in breaks the page (`breaks`): its bands as segments, its final
/// variables, and the breaks it foresaw.
fn fill_flow_at(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    breaks: &FlowBreaks,
) -> Result<Flowed> {
    // A horizontal list is filled twice: once to learn how tall each row ends, since every
    // cell of a row is as tall as its tallest, and once to lay the cells out at that height.
    // A nested report's hyphenation lasts while it is filled.
    let outer = fonts.set_hyphenation(None);
    let filled = fill_flow_inner(report, records, params, fonts, images, env, breaks);
    fonts.restore_hyphenation(outer);
    fonts.set_language(env.locale.tag);
    filled
}

fn fill_flow_inner(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    breaks: &FlowBreaks,
) -> Result<Flowed> {
    let mut row_heights = Vec::new();
    if report.horizontal {
        // The rows are read again below: this pass does not count them.
        let read = images.rows_read;
        let mut first = new_filler(report, Rows::from_slice(records, report), params.clone(), fonts, images, env)?;
        first.flow = Some(Vec::new());
        first.run()?;
        row_heights = std::mem::take(&mut first.row_heights);
        drop(first);
        images.rows_read = read;
    }
    let mut filler = new_filler(report, Rows::from_slice(records, report), params, fonts, images, env)?;
    filler.flow = Some(Vec::new());
    // The column footer prints with it where a page ends (see `Filler::page_end_footers`).
    filler.flow_footers =
        !report.horizontal && [&report.column_footer, &report.page_footer].into_iter().flatten().any(|b| !fixed_band(b));
    // JasperReports' fillSummaryNoLastFooterNewPage, in a subreport filled a page at a time.
    // A table with column footers has an empty last page footer (see `crate::table::report`).
    let last_footer = report.last_page_footer.as_ref().is_none_or(|b| b.height == 0.0 && b.elements.is_empty());
    filler.summary_alone = breaks.alone && !report.horizontal && last_footer;
    filler.row_heights = row_heights;
    // The content starts with its top margin, when it has one, as a segment of its own.
    let top = usize::from(report.margins.top > 0.0);
    filler.paging.at = breaks.at.iter().filter_map(|b| b.checked_sub(top)).collect();
    filler.paging.room = breaks.room;
    filler.paging.footer = [&report.column_footer, &report.page_footer].into_iter().flatten().map(|b| b.height).sum();
    filler.run()?;
    let foreseen = filler.paging.foreseen.iter().map(|b| b + top).collect();
    let vars = filler.var_index.iter().map(|(name, &i)| (name.clone(), filler.committed[i].value.clone())).collect();
    let broken = filler.broken;
    let marks = filler.flow.take().unwrap_or_default();
    let mut delayed_at = std::mem::take(&mut filler.paging.delayed);
    delayed_at.sort_unstable();
    let mut delayed = Delayed::default();
    let mut items: Vec<Option<PrintItem>> = match filler.pages.first_mut() {
        Some(p) => std::mem::take(&mut p.items).into_iter().map(Some).collect(),
        None => Vec::new(),
    };
    let mut segments = Vec::with_capacity(marks.len() + 2);
    if let Some(first) = marks.first() {
        if first.y > 0.0 {
            segments.push(Segment { height: first.y, items: Vec::new(), header: false, footer: false });
        }
    }
    let mut last_y = f32::NAN;
    for mark in &marks {
        let mut seg = Vec::with_capacity(mark.items.len());
        for (i, slot) in mark.items.clone().zip(&mut items[mark.items.clone()]) {
            if let Some(mut item) = slot.take() {
                translate(&mut item, 0.0, -mark.y);
                if !report.horizontal && delayed_at.binary_search(&i).is_ok() {
                    delayed.items.push((segments.len(), seg.len()));
                }
                seg.push(item);
            }
        }
        // The cells of one row of a horizontal list start at the same height: one segment.
        match segments.last_mut() {
            Some(row) if report.horizontal && (mark.y - last_y).abs() < 1e-3 => {
                row.height = row.height.max(mark.height);
                row.items.extend(seg);
            }
            _ => segments.push(Segment { height: mark.height, items: seg, header: mark.header, footer: mark.footer }),
        }
        last_y = mark.y;
    }
    if !marks.is_empty() && report.margins.bottom > 0.0 {
        segments.push(Segment { height: report.margins.bottom, items: Vec::new(), header: false, footer: false });
    }
    // The column and page footers for a page that ends after the last band, which the pages
    // this content continues past also take when they are the same whatever the values (see
    // `Segment::footer` and `Filler::flow_footer`). A report that printed nothing (no rows and
    // `whenNoDataType="NoPages"`) has no pages to continue past: it stays empty, so a
    // subreport of it is blank (isRemoveLineWhenBlank).
    if !marks.is_empty() {
        if let Some((height, laid)) = filler.page_end_footers(Values::Committed)? {
            let items = laid
                .into_iter()
                .map(|laid| {
                    let mut item = laid.item;
                    translate(&mut item, report.margins.left, 0.0);
                    item
                })
                .collect();
            segments.push(Segment { height, items, header: false, footer: true });
        }
    }
    if !delayed.items.is_empty() {
        let mut bands = 0;
        delayed.bands = segments
            .iter()
            .map(|s| {
                let before = bands;
                bands += usize::from(!s.footer);
                before
            })
            .collect();
    }
    Ok(Flowed { segments, vars, foreseen, delayed, broken })
}

/// Whether a subreport is filled a page at a time, as the report it is in gives it room, rather
/// than as one flow of bands: one with several columns, which go side by side on each page
/// (JRVerticalFiller), or filled across (`printOrder="Horizontal"`, JRHorizontalFiller, whose
/// detail bands do not grow). A list across is a flow of rows (see [`fill_flow`]).
fn fills_by_page(report: &Report) -> bool {
    report.horizontal || report.column_count > 1
}

/// The height of each page of a subreport filled a page at a time: `given` for its first pages,
/// in order, `then` for the pages after them (unbounded: all that is left goes on one page).
#[derive(Clone, Copy)]
struct Rooms<'r> {
    given: &'r [f32],
    then: f32,
    /// What breaks do where the subreport starts (see [`Breaks`]).
    breaks: Breaks,
}

/// The pages of a report filled a page at a time, how far down each is printed, and its final
/// variables.
type PagedFill = (Vec<Segment>, PageHeights, HashMap<String, Value>);

/// Of each page of content filled a page at a time: how far down it is printed, whatever room it
/// has, and, where it was given no end, the room it needs not to end before its last band (see
/// [`BandLayout::needs`]).
#[derive(Debug, Clone, Default)]
struct PageHeights {
    printed: Vec<f32>,
    needs: Vec<f32>,
}

/// The room the page of `content` that is printed next needs, when it needs more than it takes.
fn page_needs(images: &mut ImageStore, content: &Shared) -> f32 {
    let Some(paged) = find_paged(images, content) else { return 0.0 };
    let from = rest_of(images, content).from;
    paged.heights.needs.get(from).copied().unwrap_or(0.0)
}

/// Fills a subreport a page at a time, as JasperReports does at its master's page breaks, each
/// page as tall as `rooms` gives. Each page is a segment, as tall as its room when another page
/// follows it, else as far down as it is printed; its column and page footers come right below
/// its content. Also the final variables. Nothing printed: no segments.
fn fill_paged(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    rooms: Rooms,
) -> Result<PagedFill> {
    let outer = fonts.set_hyphenation(None);
    let filled = fill_paged_inner(report, records, params, fonts, images, env, rooms);
    fonts.restore_hyphenation(outer);
    fonts.set_language(env.locale.tag);
    filled
}

fn fill_paged_inner(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    rooms: Rooms,
) -> Result<PagedFill> {
    let mut filler = new_filler(report, Rows::from_slice(records, report), params, fonts, images, env)?;
    filler.breaks_apply = rooms.breaks.on;
    filler.sub = Some(SubPages {
        at_top: rooms.breaks.page_top && !rooms.breaks.above,
        rooms: rooms.given.to_vec(),
        then: rooms.then,
        columns_bottom: 0.0,
        footers_bottom: 0.0,
        extents: Vec::new(),
        needs: Vec::new(),
    });
    filler.run()?;
    let vars = filler.var_index.iter().map(|(name, &i)| (name.clone(), filler.committed[i].value.clone())).collect();
    let pages = std::mem::take(&mut filler.pages);
    let Some(sub) = filler.sub.take().filter(|_| pages.iter().any(|p| !p.items.is_empty())) else {
        return Ok((Vec::new(), PageHeights::default(), vars));
    };
    let n = pages.len();
    let printed: Vec<f32> = (0..n).map(|i| sub.extents.get(i).copied().unwrap_or(0.0) + report.margins.bottom).collect();
    let segments = pages
        .into_iter()
        .enumerate()
        .map(|(i, page)| {
            let room = sub.rooms.get(i).copied().unwrap_or(sub.then);
            let height = if (i + 1 < n && room.is_finite()) || room == BROKEN_HEIGHT { room } else { printed[i] };
            Segment { height, items: page.items, header: false, footer: false }
        })
        .collect();
    Ok((segments, PageHeights { printed, needs: sub.needs }, vars))
}

/// Content filled a page at a time (see [`fill_paged`]): the pages from index `rooms.len()` on
/// of the fill whose first pages were `rooms` tall and the next ones `then` (unbounded when
/// `None`).
#[derive(Debug, Clone)]
pub(crate) struct Paged {
    source: Arc<Refill>,
    rooms: Vec<f32>,
    then: Option<f32>,
    /// What breaks do where it starts.
    breaks: Breaks,
    heights: Arc<PageHeights>,
}

/// Remembers how `content`, filled a page at a time, is filled again, for as long as it is in use.
fn keep_paged(images: &mut ImageStore, content: &Shared, paged: Paged) {
    images.paged.retain(|(kept, _)| kept.strong_count() > 0);
    images.paged.push((Arc::downgrade(content), paged));
}

/// How `content` is filled again, when it is filled a page at a time.
fn find_paged(images: &mut ImageStore, content: &Shared) -> Option<Paged> {
    if images.paged.is_empty() {
        return None;
    }
    images.paged.retain(|(kept, _)| kept.strong_count() > 0);
    images.paged.iter().find(|(kept, _)| std::ptr::eq(kept.as_ptr(), Arc::as_ptr(content))).map(|(_, p)| p.clone())
}

/// Fills content filled a page at a time again, its first pages `rooms` tall, the one after them
/// `first` when given, the next ones `then`: its pages after `rooms`, kept with how they were
/// filled.
fn refill_paged(le: &mut LayoutEnv, paged: &Paged, first: Option<f32>, then: Option<f32>) -> Result<Shared> {
    let Paged { source, rooms, breaks, .. } = paged;
    let given: Vec<f32> = rooms.iter().copied().chain(first).collect();
    let env = EvalEnv { locale: &source.locale, groovy: source.report.language == Language::Groovy, now: source.now };
    count_run(le, &source.report.name)?;
    let read = le.images.rows_read;
    le.images.depth += 1;
    let given = Rooms { given: &given, then: then.unwrap_or(f32::INFINITY), breaks: *breaks };
    let filled = fill_paged(&source.report, &source.records, source.params.clone(), le.fonts, le.images, &env, given);
    le.images.depth -= 1;
    le.images.rows_read = read;
    let (mut pages, mut heights, _) = filled?;
    let done = rooms.len().min(pages.len());
    let pages = Arc::new(pages.split_off(done));
    heights.printed = heights.printed.split_off(done);
    heights.needs = heights.needs.split_off(done.min(heights.needs.len()));
    keep_paged(le.images, &pages, Paged { then, heights: Arc::new(heights), ..paged.clone() });
    Ok(pages)
}

/// Cuts content filled a page at a time to fit `room` (as [`settle_cut`]): its next page, filled
/// again for this room unless it already was, and the pages after it, filled for pages with as
/// much room as this one. A page with no room for a band prints its headers and footers, as in
/// JasperReports.
fn paged_cut(le: &mut LayoutEnv, mut all: Shared, mut paged: Paged, room: f32) -> Result<(Shared, usize, Option<Shared>)> {
    let mut content = rest_of(le.images, &all);
    let needs = paged.heights.needs.get(content.from).copied().unwrap_or(0.0);
    let whole = content.iter().count() == 1 && content.height().max(needs) <= room + 1e-3;
    if !whole && !paged.then.is_some_and(|then| (then - room).abs() < 1e-3) {
        // The room left on the page it starts on is no guide to the next ones.
        let starts = paged.rooms.is_empty();
        if starts {
            paged.breaks = le.breaks;
        }
        paged.then = (!starts).then_some(room);
        all = refill_paged(le, &paged, Some(room), paged.then)?;
        content = ContentRest::whole(all.clone());
        if let Some(again) = find_paged(le.images, &all) {
            paged.heights = again.heights;
        }
    }
    let pages = content.iter().count();
    if pages <= 1 {
        return Ok((all, pages, None));
    }
    paged.rooms.push(room);
    let rest = ContentRest { all: content.all.clone(), heads: Vec::new(), from: content.from + 1, index: content.index.clone() };
    let rest = keep_rest(le.images, rest);
    keep_paged(le.images, &rest, paged);
    Ok((all, 1, Some(rest)))
}

/// JasperReports' break height of a band (`JRFillBand.getBreakHeight`): the room it needs to
/// start where it is, else it goes to the next column or page. A band with
/// splitType="Immediate" starts where its first element fits; the others where all of their
/// designed height does.
fn break_height(band: &Band) -> f32 {
    match band.split_type {
        SplitType::Immediate => band.elements.iter().map(|e| e.y + e.height).fold(band.height, f32::min),
        _ => band.height,
    }
}

/// Whether a band prints the same whatever the record and the values: nothing in it is
/// evaluated.
fn fixed_band(band: &Band) -> bool {
    fn fixed(e: &Element) -> bool {
        e.print_when.is_none()
            && e.conditional.is_none()
            && e.link.is_none()
            && e.print_repeated_values
            && match &e.kind {
                ElementKind::Text(t) => matches!(t.content, TextContent::Static(_)) && t.field.is_none(),
                ElementKind::Line { .. } | ElementKind::Rectangle { .. } | ElementKind::Ellipse { .. } => true,
                ElementKind::Frame { children, .. } => children.iter().all(fixed),
                _ => false,
            }
    }
    band.print_when.is_none() && band.elements.iter().all(fixed)
}

fn new_filler<'a>(
    report: &'a Report,
    rows: Rows<'a>,
    mut params: HashMap<String, Value>,
    fonts: &'a mut FontSet,
    images: &'a mut ImageStore,
    env: &EvalEnv<'a>,
) -> Result<Filler<'a>> {
    let env = report_env(report, &mut params, env);
    fonts.set_language(env.locale.tag);
    // Built-in variables, in the order Jasper declares them.
    let count_var = |name: String, reset: ResetType| VarDef {
        name,
        class: JavaType::Integer,
        calculation: Calculation::Count,
        reset,
        increment: ResetType::None,
        expression: Some(Expr::Lit(Value::Int(1))),
        initial: Some(Expr::Lit(Value::Int(0))),
    };
    let mut defs = vec![
        count_var("REPORT_COUNT".into(), ResetType::Report),
        count_var("PAGE_COUNT".into(), ResetType::Page),
        count_var("COLUMN_COUNT".into(), ResetType::Column),
    ];
    for g in &report.groups {
        defs.push(count_var(format!("{}_COUNT", g.name), ResetType::Group(g.name.clone())));
    }
    for v in &report.variables {
        defs.push(VarDef {
            name: v.name.clone(),
            class: v.class,
            calculation: v.calculation,
            reset: v.reset.clone(),
            increment: v.increment.clone(),
            expression: v.expression.clone(),
            initial: v.initial.clone(),
        });
    }
    let stepped = defs.iter().map(|d| (!matches!(d.increment, ResetType::None)).then(VarState::default)).collect();
    // A group expression that reads variables reads them as they will be with the row at hand.
    let groups_read_variables =
        report.groups.iter().any(|g| g.expression.as_ref().is_some_and(|e| format!("{e:?}").contains("Var(")));
    let var_index = defs.iter().enumerate().map(|(i, d)| (d.name.clone(), i)).collect();

    // Parameters: supplied values, then defaults (which may reference earlier parameters).
    let builtin_params =
        ["REPORT_PARAMETERS_MAP", "REPORT_CONNECTION", "REPORT_DATA_SOURCE", "REPORT_SCRIPTLET", "REPORT_MAX_COUNT"];
    for name in builtin_params {
        params.entry(name.to_string()).or_insert(Value::Null);
    }
    // The texts of `$R{key}`: the report's own bundle, or the one it was handed (a table or
    // list inside a report uses the report's). The bundle is the one of `REPORT_LOCALE`, as in
    // JasperReports: `fr_MC`'s, though its numbers are written with `fr_FR`'s data.
    if !params.contains_key(crate::expr::eval::RESOURCE_BUNDLE) {
        let bundle_tag = match params.get("REPORT_LOCALE") {
            Some(Value::Str(tag)) => crate::format::locale::java_tag(tag),
            _ => None,
        };
        let bundle_tag = bundle_tag.as_deref().unwrap_or(env.locale.tag);
        let mut texts: serde_json::Map<String, serde_json::Value> = report
            .resource_bundle
            .as_deref()
            .and_then(|base| images.load_bundle(base, bundle_tag))
            .map(|t| t.into_iter().map(|(k, v)| (k, serde_json::Value::String(v))).collect())
            .unwrap_or_default();
        let missing = format!("{:?}", report.when_resource_missing);
        texts.insert(crate::expr::eval::RESOURCE_MISSING.into(), serde_json::Value::String(missing));
        params.insert(crate::expr::eval::RESOURCE_BUNDLE.into(), Value::Json(Arc::new(serde_json::Value::Object(texts))));
    }
    // As JasperReports: the template's default time zone, else the machine's (UTC here).
    params
        .entry("REPORT_TIME_ZONE".into())
        .or_insert_with(|| Value::str(crate::format::zone::report_default(report).unwrap_or("UTC")));
    // Dates are written on the report's clock from here on, its parameters' defaults too.
    let zone = crate::format::zone::enter(time_zone(&params)?);
    params.entry("IS_IGNORE_PAGINATION".into()).or_insert(Value::Bool(false));
    for p in report.parameters.iter().filter(|p| !ordered::is_setting(&p.name)) {
        if params.contains_key(&p.name) {
            let v = params.remove(&p.name).unwrap_or_default();
            params.insert(p.name.clone(), p.class.coerce(v));
            continue;
        }
        let v = match &p.default {
            Some(e) => {
                let empty = HashMap::new();
                let ctx = Ctx {
                    record: None,
                    report,
                    params: &params,
                    vars: &[],
                    var_index: &empty,
                    page_number: 1,
                    column_number: 1,
                    master: None,
                };
                eval(e, &ctx, &env)?
            }
            None => Value::Null,
        };
        params.insert(p.name.clone(), v);
    }
    fonts.set_hyphenation(params.get(crate::text::HYPHENATE));
    fonts.add_paragraphs(params.get(crate::text::PARAGRAPHS));

    let committed = vec![VarState::default(); defs.len()];
    Ok(Filler {
        _zone: zone,
        report,
        frame_styles: HashMap::new(),
        rows,
        filter: None,
        max_rows: None,
        params,
        fonts,
        images,
        env,
        group_values: vec![None; report.groups.len()],
        stepped,
        groups_read_variables,
        split_carry: false,
        split_tall: false,
        reprint_mode: Values::Committed,
        row: None,
        row_heights: Vec::new(),
        row_index: 0,
        defs,
        var_index,
        committed,
        estimated: None,
        pages: Vec::new(),
        page_base: 0,
        sink: None,
        held: false,
        limits: Limits::default(),
        page_number: 0,
        offset_y: 0.0,
        page_has_content: false,
        under_title: false,
        first_on_page: true,
        first_on_column: true,
        breaks_apply: true,
        broken: false,
        pending: Vec::new(),
        pending_final: Vec::new(),
        footers_done: false,
        starting_group: None,
        repeated: HashMap::new(),
        changed_groups: Vec::new(),
        rupture: None,
        footer_printed: vec![true; report.groups.len()],
        header_printed: vec![false; report.groups.len()],
        new_page: true,
        new_column: true,
        record_started: false,
        detail_on_page: false,
        reset_page_number: false,
        kept: groups::Kept::new(report),
        old_vars: None,
        ended_old: false,
        returned: Vec::new(),
        charts: {
            let mut charts = Vec::new();
            let r = report;
            let mut bands: Vec<&Band> = Vec::new();
            for b in [
                &r.background,
                &r.title,
                &r.page_header,
                &r.column_header,
                &r.column_footer,
                &r.page_footer,
                &r.last_page_footer,
                &r.summary,
                &r.no_data,
            ]
            .into_iter()
            .flatten()
            {
                bands.push(b);
            }
            bands.extend(r.detail.iter());
            for g in &r.groups {
                bands.extend(g.header.iter());
                bands.extend(g.footer.iter());
            }
            for b in bands {
                collect_charts(&b.elements, &mut charts);
            }
            charts
        },
        chart_data: HashMap::new(),
        taken: TakenRows { on: needs_all_rows(report), groups: vec![0; report.groups.len()], ..TakenRows::default() },
        column: 0,
        column_top: 0.0,
        in_column: false,
        flow: None,
        flow_header: false,
        flow_footers: false,
        flow_started: false,
        summary_alone: false,
        paging: FlowPaging::default(),
        sub: None,
        strips: None,
        filters: report.detail.iter().any(|b| !b.elements.is_empty()) && has_filter(report),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn deferred_field_properties_are_evaluated_only_for_text() {
        struct CountingScope(Cell<usize>);

        impl Scope for CountingScope {
            fn field(&self, name: &str) -> Result<Value> {
                assert_eq!(name, "value");
                self.0.set(self.0.get() + 1);
                Ok(Value::str("bad"))
            }

            fn param(&self, _name: &str) -> Result<Value> {
                unreachable!()
            }

            fn variable(&self, _name: &str) -> Result<Value> {
                unreachable!()
            }
        }

        let report = crate::parse(
            r##"<jasperReport name="deferred-fields">
                <field name="value" class="java.lang.String"/>
                <detail><band height="20"><textField evaluationTime="Report">
                    <reportElement x="0" y="0" width="100" height="20">
                        <property name="net.sf.jasperreports.export.pdf.field.type" value="Text"/>
                        <propertyExpression name="net.sf.jasperreports.export.pdf.field.value">
                            "value=" + Integer.parseInt($F{value})
                        </propertyExpression>
                        <propertyExpression name="net.sf.jasperreports.style.forecolor">"#FF0000"</propertyExpression>
                    </reportElement>
                    <textFieldExpression>"displayed"</textFieldExpression>
                </textField></band></detail>
            </jasperReport>"##,
        )
        .unwrap();
        let element = &report.detail[0].elements[0];
        let (_, styled) = crate::model::style_properties(element.conditional.as_deref().unwrap());
        let env = EvalEnv {
            locale: &crate::format::locale::EN_US,
            groovy: false,
            now: chrono::DateTime::from_timestamp(0, 0).unwrap().naive_utc(),
        };
        let mut fonts = FontSet::new();
        for part in [StyledPart::Background, StyledPart::Borders, StyledPart::Text] {
            let mut el = element.clone();
            let scope = CountingScope(Cell::new(0));
            let result = apply_style_properties(&mut el, styled.unwrap(), 0, part, &scope, &env, &mut fonts);
            if part == StyledPart::Text {
                assert!(result.unwrap_err().to_string().contains("NumberFormatException"));
                assert_eq!(scope.0.get(), 1);
            } else {
                result.unwrap();
                assert_eq!(scope.0.get(), 0);
                assert_eq!(el.forecolor, Color { r: 255, g: 0, b: 0 });
            }
        }
    }
}
