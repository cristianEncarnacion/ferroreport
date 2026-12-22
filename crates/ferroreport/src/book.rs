//! Report books: templates with `sectionType="Part"`, whose sections hold `<part>`s instead of
//! bands (see [`PART`] for how they are read).
//!
//! JasperReports fills a book with `PartReportFiller`: it reads the book's rows and works out
//! its variables and groups as a report does, and where a band would be printed it fills the
//! parts of the section instead. Each part fills its report (`SubreportFillPart`) as a report
//! of its own, on its own pages, with its own page size and page numbers, and they are put one
//! after the other in the document. A part evaluated at `Report` or `Group` time keeps its
//! place in the document and is filled when the report or its group ends, with the values of
//! then (`FillPrintPartQueue`): that is how a table of contents at the front lists the parts
//! after it. The parts filled so far are kept as pieces of the document (their pages and their
//! bookmarks), and a piece is joined to the one before it as soon as nothing waits between
//! them.
//!
//! The rules, measured with JasperReports 6.20.6:
//!
//! * a group header's parts see the group's first row and the variables before it is added; a
//!   detail's, the row and the variables with it; a group footer's, when the group changes,
//!   the group's last row and the variables with it (the previous row, as band reports print
//!   group footers), and at the end of the rows the last row;
//! * a part evaluated at `Group` time is filled right after the footers of its group, with the
//!   same values; one at `Report` time after the last group footers;
//! * `PAGE_NUMBER` of the book is 1 (it has no pages of its own);
//! * the bookmarks a part gets (`net.sf.jasperreports.bookmarks.data.source.parameter`) are
//!   those of the first piece of the document, from the front, that has any: the parts after a
//!   table of contents at the front, but not the table of contents itself. Their fields are
//!   `level`, `label`, `pageIndex` (from 0, counted from the start of that piece) and
//!   `elementAddress`. The book collects them only with
//!   `net.sf.jasperreports.print.create.bookmarks`. Missing levels are left out in a piece
//!   after a part still to be filled, and filled with empty bookmarks in the one at the front
//!   (unless `net.sf.jasperreports.print.collapse.missing.bookmark.levels` says to leave them
//!   out there too), as `BookmarkHelper` does;
//! * `MASTER_CURRENT_PAGE` and `MASTER_TOTAL_PAGES` (`evaluationTime="Master"`) count the pages
//!   of the whole book. They are only known when every part is filled: a book whose parts
//!   print them is filled twice, the second time with the page each part starts on.

use super::*;

/// The hidden parameter that tells a part's report where its pages start in the book and how
/// many pages the book has (a JSON array of the two numbers, the first from 0), for its
/// `MASTER_CURRENT_PAGE` and `MASTER_TOTAL_PAGES`.
const MASTER_PAGES: &str = "\u{0}MasterPages";

/// The first page of the part a report fills (from 0) and the book's number of pages, when
/// the report is a part of a book being filled the second time (see [`MASTER_PAGES`]).
pub(super) fn master_pages(params: &HashMap<String, Value>) -> Option<(i32, i32)> {
    let Some(Value::Json(pages)) = params.get(MASTER_PAGES) else { return None };
    Some((pages.get(0)?.as_i64()? as i32, pages.get(1)?.as_i64()? as i32))
}

/// Whether a report is a book: some of its sections hold parts.
pub(crate) fn is_book(report: &Report) -> bool {
    sections(report).any(|b| b.elements.iter().any(|e| settings(e).is_some()))
}

fn sections(report: &Report) -> impl Iterator<Item = &Band> {
    report.groups.iter().flat_map(|g| g.header.iter().chain(&g.footer)).chain(&report.detail)
}

/// When a part is filled.
#[derive(Debug, Clone, PartialEq)]
enum Time {
    Now,
    Report,
    Group(String),
}

/// What [`PART`] says of a part.
#[derive(Debug, Clone)]
struct Settings {
    time: Time,
    /// The parameter that gets the bookmarks of the parts filled so far.
    bookmarks: Option<String>,
    /// The book collects bookmarks (`net.sf.jasperreports.print.create.bookmarks`).
    collect: bool,
    /// The book leaves missing bookmark levels out
    /// (`net.sf.jasperreports.print.collapse.missing.bookmark.levels`).
    collapse: bool,
}

fn settings(el: &Element) -> Option<Settings> {
    let json: serde_json::Value = serde_json::from_str(el.key.as_deref()?.strip_prefix(PART)?).ok()?;
    let time = match json["time"].as_str() {
        Some("Report") => Time::Report,
        Some("Group") => Time::Group(json["group"].as_str().unwrap_or_default().to_string()),
        _ => Time::Now,
    };
    Some(Settings {
        time,
        bookmarks: json["bookmarks"].as_str().map(str::to_string),
        collect: json["collect"].as_bool().unwrap_or(false),
        collapse: json["collapse"].as_bool().unwrap_or(false),
    })
}

/// A bookmark of the document: an element with a bookmark level (`BasePrintBookmark`).
#[derive(Debug, Clone)]
struct Mark {
    level: u32,
    /// Its anchor name, or else its element's text (none for other elements).
    label: Option<String>,
    /// The page it is on, from 0, in the piece of the document it was collected in.
    page: usize,
    address: Option<String>,
}

/// The bookmarks of a piece of the document, in the order of the tree they make (each one
/// under the last one of a lower level before it), as `BookmarkStack` keeps them.
#[derive(Debug)]
struct Marks {
    list: Vec<Mark>,
    /// The bookmarks a new one may go under: level, page and address, the root first.
    open: Vec<(u32, usize, Option<String>)>,
    /// Missing levels are left out, instead of being filled with empty bookmarks.
    collapse: bool,
}

impl Marks {
    fn new(collapse: bool) -> Marks {
        Marks { list: Vec::new(), open: vec![(0, 0, None)], collapse }
    }

    fn add(&mut self, level: u32, label: Option<String>, page: usize, address: Option<String>) {
        while self.open.len() > 1 && self.open.last().is_some_and(|o| o.0 >= level) {
            self.open.pop();
        }
        if !self.collapse {
            // Empty bookmarks, on the parent's page, keep the levels in between.
            let (parent, parent_page, parent_address) = self.open.last().cloned().unwrap_or((0, 0, None));
            for missing in parent + 1..level {
                self.list.push(Mark {
                    level: missing,
                    label: Some(String::new()),
                    page: parent_page,
                    address: parent_address.clone(),
                });
                self.open.push((missing, parent_page, parent_address.clone()));
            }
        }
        self.list.push(Mark { level, label, page, address: address.clone() });
        self.open.push((level, page, address));
    }

    /// The bookmarks as the rows a part reads them from (`BookmarksFlatDataSource`).
    fn rows(&self) -> serde_json::Value {
        serde_json::Value::Array(
            self.list
                .iter()
                .map(
                    |m| serde_json::json!({"level": m.level, "label": m.label, "pageIndex": m.page, "elementAddress": m.address}),
                )
                .collect(),
        )
    }
}

/// A filled page of the book.
struct Page {
    page: PrintPage,
    /// Its width and height (those of its part's report).
    size: (f32, f32),
    landscape: bool,
    /// The part filling it came from, counted in the order parts are filled.
    fill: usize,
    /// The sheet name, carried by the first page of this part.
    part_name: Option<String>,
}

/// A piece of the document filled so far (`FilledPrintPart`).
struct Output {
    pages: Vec<Page>,
    /// Its bookmarks, when the book collects them.
    marks: Option<Marks>,
}

impl Output {
    /// Adds the pages of a filled part, and their bookmarks.
    fn add(&mut self, pages: Vec<Page>) {
        for page in pages {
            if let Some(marks) = &mut self.marks {
                let index = self.pages.len();
                let mut found = Vec::new();
                bookmarks(&page.page.items, &mut found);
                for (i, (level, label)) in found.into_iter().enumerate() {
                    marks.add(level, label, index, Some(i.to_string()));
                }
            }
            self.pages.push(page);
        }
    }

    /// Adds another piece of the document after this one.
    fn append(&mut self, next: Output) {
        let offset = self.pages.len();
        if let (Some(marks), Some(more)) = (&mut self.marks, next.marks) {
            for m in more.list {
                marks.add(m.level, m.label, m.page + offset, m.address);
            }
        }
        self.pages.extend(next.pages);
    }
}

/// The bookmarks among a page's items: level and label (its anchor, or else the text of its
/// element), in order.
fn bookmarks(items: &[PrintItem], out: &mut Vec<(u32, Option<String>)>) {
    for (i, item) in items.iter().enumerate() {
        match item {
            PrintItem::Link(info) if info.bookmark > 0 && !is_page_size(info) && !crate::chart::native::is_marker(info) => {
                let label = info.anchor.clone().or_else(|| {
                    items[i + 1..].iter().take_while(|item| !matches!(item, PrintItem::Link(_))).find_map(|item| match item {
                        PrintItem::Cell(cell, _) => Some(cell.text.clone()),
                        _ => None,
                    })
                });
                out.push((info.bookmark, label));
            }
            PrintItem::Cell(_, inner) => bookmarks(std::slice::from_ref(inner), out),
            PrintItem::Group(inner) | PrintItem::Paragraphs(_, inner) | PrintItem::Transform(_, inner) => bookmarks(inner, out),
            _ => {}
        }
    }
}

/// A place in the document: a piece filled already, or a part still to be filled there.
enum Slot {
    Filled(Output),
    Waiting(usize),
}

/// The pieces of the document in order (`FillPrintPartQueue`). The first is always filled.
struct Queue {
    slots: Vec<Slot>,
    /// The book collects bookmarks.
    collect: bool,
    waiting: usize,
}

impl Queue {
    fn new(collect: bool, collapse: bool) -> Queue {
        let first = Output { pages: Vec::new(), marks: collect.then(|| Marks::new(collapse)) };
        Queue { slots: vec![Slot::Filled(first)], collect, waiting: 0 }
    }

    fn new_output(&self) -> Output {
        Output { pages: Vec::new(), marks: self.collect.then(|| Marks::new(true)) }
    }

    /// Adds a part filled now at the end.
    fn append(&mut self, pages: Vec<Page>) {
        if !matches!(self.slots.last(), Some(Slot::Filled(_))) {
            let output = self.new_output();
            self.slots.push(Slot::Filled(output));
        }
        if let Some(Slot::Filled(output)) = self.slots.last_mut() {
            output.add(pages);
        }
    }

    /// Keeps a place at the end for a part filled later; returns its number.
    fn wait(&mut self) -> usize {
        self.waiting += 1;
        self.slots.push(Slot::Waiting(self.waiting));
        self.waiting
    }

    /// Puts the pages of the part that waited as `id` in its place.
    fn fill_waiting(&mut self, id: usize, pages: Vec<Page>) {
        let Some(i) = self.slots.iter().position(|s| matches!(s, Slot::Waiting(w) if *w == id)) else { return };
        let at = if let Slot::Filled(previous) = &mut self.slots[i - 1] {
            previous.add(pages);
            self.slots.remove(i);
            i - 1
        } else {
            let mut output = self.new_output();
            output.add(pages);
            self.slots[i] = Slot::Filled(output);
            i
        };
        // The pieces filled after it join it, up to the next part still to be filled.
        while let Some(Slot::Filled(_)) = self.slots.get(at + 1) {
            if let (Slot::Filled(next), Some(Slot::Filled(output))) = (self.slots.remove(at + 1), self.slots.get_mut(at)) {
                output.append(next);
            }
        }
    }

    /// The bookmarks of the first piece, from the front, that has any.
    fn first_marks(&self) -> Option<&Marks> {
        self.slots.iter().find_map(|s| match s {
            Slot::Filled(Output { marks: Some(m), .. }) if !m.list.is_empty() => Some(m),
            _ => None,
        })
    }

    /// The document's pages, once every part is filled.
    fn pages(self) -> Vec<Page> {
        let mut pages = Vec::new();
        for slot in self.slots {
            if let Slot::Filled(output) = slot {
                pages.extend(output.pages);
            }
        }
        pages
    }
}

/// What a fill of the book needs besides the book's own filler.
struct Run<'p> {
    queue: Queue,
    /// Parts filled so far.
    fills: usize,
    /// The second fill: the page each part filling starts on, and the book's number of pages.
    master: Option<(&'p [usize], usize)>,
    /// Some part's report prints `MASTER_CURRENT_PAGE` or `MASTER_TOTAL_PAGES`.
    uses_master: bool,
    /// Parts evaluated at Report time, and at the end of each group (by group), waiting.
    at_report: Vec<(usize, &'p Element)>,
    at_group: HashMap<String, Vec<(usize, &'p Element)>>,
}

/// Fills a report book.
pub(super) fn fill(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    limits: Limits,
) -> Result<PrintDocument> {
    let settings = sections(report).flat_map(|b| &b.elements).find_map(settings);
    let (collect, collapse) = settings.map_or((false, false), |s| (s.collect, s.collapse));
    let read = images.rows_read;
    // The texts of elements, which bookmarks without an anchor name are listed with.
    images.skip_cells = false;
    let (pages, uses_master) = fill_once(report, records, params.clone(), fonts, images, env, limits, collect, collapse, None)?;
    let pages = if uses_master {
        // MASTER_CURRENT_PAGE and MASTER_TOTAL_PAGES: the same again, now that it is known where
        // each part starts.
        let mut starts = Vec::new();
        for (i, page) in pages.iter().enumerate() {
            if starts.len() <= page.fill {
                starts.resize(page.fill + 1, usize::MAX);
            }
            starts[page.fill] = starts[page.fill].min(i);
        }
        let total = pages.len();
        drop(pages);
        images.rows_read = read;
        let master = Some((starts.as_slice(), total));
        fill_once(report, records, params, fonts, images, env, limits, collect, collapse, master)?.0
    } else {
        pages
    };
    limits.check_pages(pages.len())?;
    let size = (report.page_width, report.page_height);
    let pages = pages
        .into_iter()
        .map(|mut p| {
            let override_size = (p.size != size).then_some(p.size);
            if override_size.is_some() || p.part_name.is_some() || p.landscape != report.landscape {
                // A size marker without a part name must carry dimensions, even if only orientation changed.
                let size = if p.part_name.is_some() { override_size } else { Some(p.size) };
                p.page.items.insert(0, page_size_item(size, p.landscape, p.part_name));
            }
            p.page
        })
        .collect();
    Ok(PrintDocument {
        name: report.name.clone(),
        page_width: report.page_width,
        page_height: report.page_height,
        landscape: report.landscape,
        pdf: report.pdf.clone(),
        office: report.office.clone(),
        pages,
    })
}

/// Fills the book once: its pages, and whether some part prints the book's page numbers.
#[allow(clippy::too_many_arguments)]
fn fill_once(
    report: &Report,
    records: &[Record],
    params: HashMap<String, Value>,
    fonts: &mut FontSet,
    images: &mut ImageStore,
    env: &EvalEnv,
    limits: Limits,
    collect: bool,
    collapse: bool,
    master: Option<(&[usize], usize)>,
) -> Result<(Vec<Page>, bool)> {
    let mut f = new_filler(report, Rows::from_slice(records, report), params, fonts, images, env)?;
    f.limits = limits;
    // A book has no pages of its own: its PAGE_NUMBER stays 1.
    f.page_number = 1;
    let mut run = Run {
        queue: Queue::new(collect, collapse),
        fills: 0,
        master,
        uses_master: false,
        at_report: Vec::new(),
        at_group: HashMap::new(),
    };
    let groups = &report.groups;
    if f.rows.advance(f.images)? {
        f.reset_where(|_| true)?;
        let mut first = true;
        loop {
            if let Some(gi) = f.group_rupture()? {
                if !first {
                    for g in groups[gi..].iter().rev() {
                        section(&mut f, &mut run, &g.footer, Values::Old)?;
                    }
                    for g in &groups[gi..] {
                        waiting(&mut f, &mut run, Some(&g.name), Values::Old)?;
                    }
                    let changed: Vec<&str> = groups[gi..].iter().map(|g| g.name.as_str()).collect();
                    f.reset_where(|rt| matches!(rt, ResetType::Group(g) if changed.contains(&g.as_str())))?;
                }
                for g in &groups[gi..] {
                    section(&mut f, &mut run, &g.header, Values::Committed)?;
                }
            }
            f.estimated = Some(f.calculate(&f.committed.clone())?);
            section(&mut f, &mut run, &report.detail, Values::Estimated)?;
            if let Some(est) = f.estimated.take() {
                f.committed = est;
            }
            first = false;
            if !f.rows.advance(f.images)? {
                break;
            }
        }
        for g in groups.iter().rev() {
            section(&mut f, &mut run, &g.footer, Values::Committed)?;
        }
        for g in groups {
            waiting(&mut f, &mut run, Some(&g.name), Values::Committed)?;
        }
    }
    waiting(&mut f, &mut run, None, Values::Committed)?;
    Ok((run.queue.pages(), run.uses_master))
}

/// Fills the parts of a section (its band of parts) as their evaluation time says.
fn section<'p>(f: &mut Filler, run: &mut Run<'p>, bands: &'p [Band], mode: Values) -> Result<()> {
    for el in bands.iter().flat_map(|b| &b.elements) {
        let Some(settings) = settings(el) else { continue };
        match &settings.time {
            Time::Now => {
                let pages = fill_part(f, run, el, &settings, mode)?;
                run.queue.append(pages);
            }
            Time::Report => {
                let id = run.queue.wait();
                run.at_report.push((id, el));
            }
            Time::Group(group) => {
                let id = run.queue.wait();
                run.at_group.entry(group.clone()).or_default().push((id, el));
            }
        }
    }
    Ok(())
}

/// Fills the parts waiting for the end of `group` (or of the report).
fn waiting(f: &mut Filler, run: &mut Run, group: Option<&str>, mode: Values) -> Result<()> {
    let parts = match group {
        Some(g) => run.at_group.remove(g).unwrap_or_default(),
        None => std::mem::take(&mut run.at_report),
    };
    for (id, el) in parts {
        let Some(settings) = settings(el) else { continue };
        let pages = fill_part(f, run, el, &settings, mode)?;
        run.queue.fill_waiting(id, pages);
    }
    Ok(())
}

/// Fills one part (`FillPart.fill`): its pages, none when it is not printed.
fn fill_part(f: &mut Filler, run: &mut Run, el: &Element, settings: &Settings, mode: Values) -> Result<Vec<Page>> {
    let ElementKind::Subreport(sr) = &el.kind else { return Ok(Vec::new()) };
    let vars = f.ctx_vars(mode).to_vec();
    let record = f.rows.record(mode).cloned();
    let value = |f: &Filler, e: &Expr| f.eval_with(e, &vars, record.as_ref());
    if let Some(when) = &el.print_when {
        if !condition(&value(f, when)?, &f.env)? {
            return Ok(Vec::new());
        }
    }
    let location = match &sr.expr {
        Some(e) => match value(f, e)? {
            Value::Str(s) => s,
            Value::Null => return Ok(Vec::new()),
            other => return Err(Error::eval(format!("part report expression returned {}", other.type_name()))),
        },
        None => return Ok(Vec::new()),
    };
    let part = f.images.load_report(&location)?;
    if is_book(&part) {
        return Err(Error::Unsupported(format!("part `{location}`: a part whose report is a book itself")));
    }
    let mut part_name =
        Some(match el.link.as_ref().and_then(|link| link.anchor_name.as_ref()).map(|name| value(f, name)).transpose()? {
            Some(Value::Str(name)) if !name.trim().is_empty() => name.to_string(),
            _ => part.name.clone(),
        });
    let mut params = HashMap::new();
    if let Some(e) = &sr.parameters_map {
        if let Value::Json(map) = value(f, e)? {
            if let Some(obj) = map.as_object() {
                for (k, v) in obj {
                    let class = part.parameters.iter().find(|p| &p.name == k).map(|p| p.class).unwrap_or(JavaType::Object);
                    params.insert(k.clone(), crate::data::json_to_value(v, class)?);
                }
            }
        }
    }
    for (name, e) in &sr.parameters {
        params.insert(name.clone(), value(f, e)?);
    }
    {
        let ctx = Ctx {
            record: record.as_ref(),
            report: f.report,
            params: &f.params,
            vars: &vars,
            var_index: &f.var_index,
            page_number: f.page_number,
            column_number: 1,
            master: None,
        };
        params.entry("REPORT_LOCALE".into()).or_insert_with(|| ctx.param("REPORT_LOCALE").unwrap_or_default());
        params.entry("REPORT_TIME_ZONE".into()).or_insert_with(|| ctx.param("REPORT_TIME_ZONE").unwrap_or_default());
        inherit_hyphenation(&mut params, &part, &ctx);
    }
    // Where its rows come from: the bookmarks, a data source handed to it as a parameter, or its
    // query when it is handed the connection.
    let mut rows = None;
    if let Some(name) = &settings.bookmarks {
        let marks = run.queue.first_marks().map_or(serde_json::Value::Array(Vec::new()), Marks::rows);
        if name == "REPORT_DATA_SOURCE" {
            rows = Some(marks);
        } else {
            params.insert(name.clone(), Value::Json(Arc::new(marks)));
        }
    }
    if rows.is_none() {
        if let Some(Value::Json(source)) = params.get("REPORT_DATA_SOURCE") {
            if source.is_array() {
                rows = Some((**source).clone());
            }
        }
    }
    let part_env = EvalEnv { locale: f.env.locale, groovy: part.language == Language::Groovy, now: f.env.now };
    let records = match rows {
        Some(rows) => crate::data::records_from_json(&part, &rows)?,
        None => match (&f.images.connection, &part.query, sr.parameters.iter().any(|(n, _)| n == "REPORT_CONNECTION")) {
            (Some(conn), Some(_), true) => {
                let conn = conn.clone();
                query_records(&part, &params, &conn, &part_env, rows_left(f.images))?
            }
            _ => Vec::new(),
        },
    };
    let fill = run.fills;
    run.fills += 1;
    if let Some((starts, total)) = run.master {
        let first = starts.get(fill).copied().filter(|&s| s != usize::MAX).unwrap_or(0);
        params.insert(MASTER_PAGES.into(), Value::Json(Arc::new(serde_json::json!([first, total]))));
    }
    run.uses_master |= prints_master(&part);
    check_time(f.images)?;

    let limits = f.limits;
    let mut filler = new_filler(&part, Rows::from_slice(&records, &part), params, &mut *f.fonts, &mut *f.images, &part_env)?;
    filler.limits = limits;
    filler.run()?;
    let returned: Vec<(usize, Calculation, Value)> = sr
        .returns
        .iter()
        .filter_map(|r| {
            let to = *f.var_index.get(&r.to)?;
            let value = filler.var_index.get(&r.from).map(|&i| filler.committed[i].value.clone()).unwrap_or(Value::Null);
            Some((to, r.calculation, value))
        })
        .collect();
    let doc = filler.document();
    for (i, calculation, value) in returned {
        f.apply_return(i, calculation, value);
    }
    let size = (doc.page_width, doc.page_height);
    Ok(doc
        .pages
        .into_iter()
        .map(|page| Page { page, size, landscape: doc.landscape, fill, part_name: part_name.take() })
        .collect())
}

/// Whether a report prints `MASTER_CURRENT_PAGE` or `MASTER_TOTAL_PAGES` itself.
fn prints_master(report: &Report) -> bool {
    fn any(elements: &[Element]) -> bool {
        elements.iter().any(|e| match &e.kind {
            ElementKind::Text(t) => {
                matches!(&t.content, TextContent::Expression { evaluation_group: Some(g), .. } if g == MASTER_EVALUATION)
            }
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
    .chain(&r.detail)
    .chain(r.groups.iter().flat_map(|g| g.header.iter().chain(&g.footer)))
    .any(|b| any(&b.elements))
}
