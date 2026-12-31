# Changelog

Every release of ferroreport, newest first. From 1.0.0 on, versions follow
[semantic versioning](https://semver.org); what that covers is in the README under
[Stability](README.md#stability).

## Unreleased

- **Formats made with a locale write in it**: `new SimpleDateFormat("MMMM", Locale.FRANCE)` and
  `new DecimalFormat("#,##0.00", new DecimalFormatSymbols(Locale.GERMANY))` (or
  `DecimalFormatSymbols.getInstance(...)`) wrote in the report's locale. The locale can be a
  constant (`Locale.US`), `new Locale("es", "ES")`, `Locale.of`, `Locale.forLanguageTag("es-ES")`
  or a parameter, and a null one makes the expression null, as in JasperReports.
- **PDF text copies as written in Edge and Firefox too**: a letter drawn with several
  glyphs (Thai `ดื่`, `น้ำ`, Lao, Khmer and Myanmar syllables, Hindi, Bengali and Tamil vowel
  signs) is now one glyph of the embedded font that stands for all of its text, as an `é` is.
  Edge and Firefox ignore the actual text that said so before: they gave `ำ` as `ํ` and `า`, and
  Edge put a space between two marks (`ดื ่ม`). A zero width space no longer reads as a space, nor
  a bracket in English text after Arabic as its mirror image. Pages look the same, and selecting
  takes the whole letter with its marks. A PDF with such text grows by about 30 bytes for each
  different letter with marks. Arabic and Hebrew letters and fonts with CFF outlines (most OTF
  files) are written as before. Ghostscript, when it rewrites a PDF, loses the text of letters of
  three characters or more ([its bug 704674](https://bugs.ghostscript.com/show_bug.cgi?id=704674));
  the page stays the same.
- **Different embedded fonts have different names**: two PDFs with the same letters in another
  order had fonts of the same name, which a tool that joins PDFs can take one for the other.
- **Locales: Thai**, `th` and `th_TH` (the new `locale::TH` and `locale::TH_TH`), with Java 21's data
  instead of en_US's: `วันอังคาร 29 ธันวาคม`, `ธ.ค.`, `ก่อนเที่ยง`/`หลังเที่ยง`, `29/12/69 14:07` for a date
  without a pattern, the date and time styles and `TIME()`. In a th_TH report years are in the
  Buddhist era (2569 for 2026) where JasperReports 6.20.6 writes them so: in text fields, time axes
  of charts, `SimpleDateFormat`, `msg()` and `YEAR()`. They stay Gregorian in `DATEFORMAT()`, in
  `th` and in Thai with another country. What JasperReports formats in the JVM's locale, as
  `new SimpleDateFormat(pattern)` and a time axis without a `tickLabelMask`, goes by the report's,
  as it did. A template that adds 543 to `YEAR()` itself gives 3112 now, as in JasperReports. In an
  ODS with `--xlsx-numbers`, th_TH dates with a year stay text, as JasperReports writes them,
  instead of becoming date cells. Zones other than UTC keep their English names.

## 1.12.1

A security fix for `ferroreport serve`: update if it runs behind a proxy. Also a library for .NET,
and Thai, Lao, Khmer and Myanmar text that breaks between words everywhere and copies out of a PDF
as written, by p-jirayusakul.

- **Security, `ferroreport serve`**: a request with a `Transfer-Encoding` other than `chunked` could
  pass for two behind a proxy that goes by its `Content-Length` (request smuggling,
  RUSTSEC-2026-0730), and header lines with a bare CR or LF were accepted (RUSTSEC-2026-0729; the
  request ID, the only header sent back, was already checked). Both are answered with 400 now
  (tiny_http 0.12.2). The other commands and the libraries are not affected.
- **A library for .NET** (`bindings/dotnet`, .NET 8 or newer, no dependencies), with the design of
  the Java one: `Ferroreport.Local()` runs the engine as a child process and
  `Ferroreport.Server(uri, token)` talks to `ferroreport serve`. Rows stream from a `DbDataReader`
  or any `IEnumerable`, and a `CancellationToken` stops the render. It is not on NuGet yet: its
  README says how to reference the project or pack it, and `examples/integrations/aspnet-core` is
  a service that uses it (#92).
- **Thai and Lao PDFs copy and search as written**: the vowel `ำ` (Lao `ຳ`) ends with the glyph of
  the letter `า`, and that glyph took the text of the first syllable that used it for the whole
  document, so after `น้ำ` the word `ราคา` was copied as `รน้ำคน้ำ`. The letter now reads as itself. The
  vowels of Bengali and Tamil that are drawn in two parts had the same problem. Pages look the
  same. Readers that ignore the actual text of a PDF (Firefox) give `ำ` as the two signs it is
  drawn with, `ํ` and `า`.
- **Thai, Lao, Khmer and Myanmar lines break between words in every text**: styled, HTML and RTF
  markup, paragraph indents and tab stops cut words where the line ended (`เดื|อน`), while plain
  text broke between them since 1.12.0. Now all of them do, and at a zero-width space (`U+200B`),
  and a number written next to a word, or in the digits of these scripts, stays whole
  (`ราคา1,250.50`). Such texts can take another number of lines than before. As in plain text,
  JasperReports breaks Thai like this only in a Thai Java runtime and with
  `net.sf.jasperreports.export.pdf.force.linebreak.policy`, and the other three at spaces alone.

## 1.12.0

The largest release so far. Pages break, groups stay together, rows sort and HTML lists read as in
JasperReports, which now renders every test template next to ferroreport on each pull request.
Word documents that flow have real headers, links and tables; PowerPoint gets native tables with
merged cells; Excel and reports without pages have no length limit. The designer adds groups,
several parts at once and barcodes, and numbers keep every digit. No public Rust type or
signature changes, but some output does: where ferroreport did not do what JasperReports does
(breaks, groups, subreports near the bottom of a page, `<sortField>` and `<filterExpression>`,
which were ignored), reports that use it come out different from 1.11.0.

- **JasperReports in CI**: a workflow renders every fixture with JasperReports 6.20.6 and with
  ferroreport on each pull request and compares them (pages pixel by pixel, XLSX and CSV byte by
  byte). `tools/oracle/pom.xml` lists the jars, `tools/compare.py --explain` names the words that
  moved, and `tools/compare_sheets.py` says which rows and cells differ. The one fixture with a
  known difference (hyphenation, which JasperReports does not do) is listed in it with the reason.
- **Groups kept together** (`keepTogether="true"`): when the page or column ends inside the group,
  what it has printed goes to the next one with it, as in JasperReports. It was ignored, as were
  `minDetailsToStartFromTop`, `preventOrphanFooter`, `footerPosition` (`StackAtBottom`,
  `ForceAtBottom`, `CollateAtBottom`), `isResetPageNumber` and `isReprintHeaderOnEachColumn`: they
  all do what they say now. In subreports and tables too, where `isStartNewPage`,
  `isReprintHeaderOnEachPage` and `minHeightToStartNewPage` were ignored as well.
- **Sorted rows** (`<sortField>`): the rows are put in order before the report is filled, by fields
  or variables, ascending or descending, texts as in a dictionary (`Ángel` next to `angel`, and in
  Spanish `Ñame` after `Nube`), in the report and in the subdatasets of tables,
  lists, charts and crosstabs. It was ignored. `SORT_FIELDS` among the parameters adds more. A
  report that sorts keeps all its rows in memory.
- **`<filterExpression>`** leaves rows out of a dataset, and `REPORT_MAX_COUNT` among the
  parameters stops after that many, both after sorting. Both were ignored.
- A page footer that prints a field shows the last row of its page, not the first of the next one,
  when the page ends before a row. A second detail band that goes to the next page, and a row that
  moves there because it may not be split, count in the page totals where JasperReports counts them.
- A group nested in one that starts a page does not start another one right after its header.
- **Designer: groups** (#102). Group the rows by a field, or by the month or year of a date: the
  group gets an area before and after its rows, a name, and settings (start on a new page, print
  its start again on every page, room to start, keep on one page). Groups can be
  reordered and removed; removing one takes out the totals only it showed and leaves nothing that
  names it. A group opened without a header or footer has a place for them.
- **Designer: several parts at once** (#100). Shift or Ctrl + click, a rectangle on empty paper,
  Ctrl+A, or Space and Tab from the keyboard; then move, delete, duplicate, copy, cut and paste
  them together, align them, space them evenly, and give them the same width or height. Every
  action is one step of undo.
- **Designer: barcodes and QR codes** (#103). Add and edit the 15 barcode4j and ZXing types the
  engine draws, with their value as text and fields; the page draws the real barcode with the
  first row of the data.
- **Designer on small screens:** the page and its panels fit a phone's screen (they did not fit
  below about 800 pixels).
- Converting a template to `.ferro` no longer writes the line breaks inside an empty band
  as a text (`groupFooter 0 := "\n\t"`).
- **PowerPoint: native tables with merged cells** (#302). With `ferroreport.export.pptx.tables`,
  table components, crosstabs, headings of two levels and totals that take several columns are
  one table, with `gridSpan` and `rowSpan`. Texts keep the place they have in the PDF,
  turned texts stay turned, and links in a table are kept.
- **PowerPoint: say what is a table** (#310). The new property `ferroreport.export.pptx.table`
  (`true` or `false`) on a band, frame, table, list, crosstab or text decides it, whatever is
  detected. With `ferroreport.export.pptx.tables`, texts that are only aligned (a form's labels
  and values, bullets and their texts, addresses side by side) are not taken for a table any more.
- **PowerPoint:** a report that ignores pagination gets the native tables and the theme its
  template asks for; they were left out.
- **Whole numbers keep every digit.** A `java.lang.Long` above 2^53 lost its last digits
  (9007199254740993 printed as 9007199254740992), in fields, parameters, group keys and sums; so
  did `java.math.BigInteger`, which now holds 28 digits instead of stopping at 9223372036854775807.
  The average of a `Long` variable divides as whole numbers, as JasperReports does.
  `BigInteger.divide` drops the fraction.
- The average of a `BigDecimal` variable whose sum has more than 16 digits keeps as many as the
  sum, and a half is rounded up, as in JasperReports; it was cut to 16.
- A number with 16 or 17 digits in the JSON (`0.30000000000000004`, as Java and JavaScript write a
  double) could be read as the double next to it. It is now read exactly.
- A JSON number too large for an `Integer`, `Short` or `Byte` field is narrowed as Java does, which
  is what JasperReports prints; it stopped at the limit of an int. The same number as a string is
  an error, and so is `"NaN"`, which gave 0.
- A `BigDecimal` with a fraction longer than 28 digits is rounded instead of failing the report.
- **Dates without seconds**, as Java writes them when they are zero (`2026-03-05T10:30-04:00`,
  `2026-03-05T10:30Z`), with a zone's name after the offset or with an offset such as `-0400`, are
  accepted in date fields, parameters and `--now`.
- **`java.sql.Time` fields** accept `10:30`, `10:30:00` and `10:30:00.5`, with or without an offset.
  Before, only full dates.
- **An empty input is no rows**: `-d -` with nothing on standard input (what the Java library writes
  for an empty list), an empty `-d` file and a Python generator that gives nothing print the
  report's `whenNoDataType`, instead of the error "expected a JSON array of objects".
- `SimpleDateFormat.format()` of a null date makes the expression null, as in JasperReports,
  instead of failing the report.
- With `--db`, a decimal parameter that is a whole number of more than 15 digits reaches SQLite and
  SQL Server with all of them.
- Java library: a `BigInteger` larger than a long is sent with all its digits.
- **Word that flows** (`--docx-flow` and its other names) now looks like the report. Only this
  mode changes: Word documents laid out by pages, the default, are the same.
  - The page header and page footer are Word's own, repeated on every page, with `PAGE` and
    `NUMPAGES` fields where the report prints the page number and the total. The first page has its
    own when the report's is different (a `printWhenExpression` on `$V{PAGE_NUMBER}`, or a title
    printed above the header). A header or footer whose values change along the report stays in
    the text, once, as before. The report's `background` goes behind the text of every page (#301).
  - Links and anchors work: web pages, other files, anchors and pages, on texts and images (#301).
  - Lines, rectangles and frames are drawn as borders and backgrounds of paragraphs, rows and
    cells; a frame around several lines is a table of one cell (#301, #307).
  - Tables keep the report's padding, row heights and empty cells, and only the borders the
    report has (they had a black grid). Group headings and totals between rows are rows of the
    same table, crosstab headings span their rows, and elements side by side stay side by side
    (#307).
  - `pages` (`render_document`, `renderDocument`, the CLI) is an estimate of Word's pages from the
    heights of what is written, instead of always 1 (#308).
  - Numbered lists start from the number the report prints (each started from 1).
- **Excel, beyond the first page** (#303): `freeze.row.edge` and `freeze.column.edge` freeze the
  panes at the first element that asks for it on any page, not only on the first one.
  `auto.fit.column` measures texts with the metrics of their font instead of counting characters,
  and texts over several columns widen the columns they cover until they fit. LibreOffice shows
  the value stored with a formula instead of calculating it: the report property
  `ferroreport.export.xls.formula.values="false"` writes formulas without one, so it calculates
  them (Excel does either way).
- **The autofilter ends at the last row of data** (#309): totals, group footers after the last row
  and page footers are left out, so sorting does not move them and `SUBTOTAL` can be used in them.
  A filter `End` under the headings (on a field of the detail, as in JasperReports, or on a total)
  is the last row of the range. It used to go down to the last row of the sheet.
- **Reports without pages, of any length** (#305): `isIgnorePagination` had a limit of 8,000,000
  points (about 500,000 rows), after which the report was cut into pages, and positions rounded to
  half a point near it. There is no limit now. Excel and ODS are written as they are filled (long
  reports read their rows twice, ODS three times, as with pages) and CSV and HTML keep only their
  text in memory: 500,000 rows peak at 120 MB in XLSX and 62 MB in CSV. PDF, Word, PowerPoint and
  ODT, and report books, still hold the whole page.
- **Report books honor `isIgnorePagination`** (#305) and `IS_IGNORE_PAGINATION`: each part is one page
  as tall as its content, unless the part is given the parameter as `false`; a part whose report has
  the attribute does so in any book.
- Reports without pages follow JasperReports in what they did not: page and column breaks, groups
  that start a page or column, and titles and summaries on pages of their own are ignored (they
  made more pages), and the footers go under the last band's own height, not right under its last
  text, so the page can be a few points taller than in 1.11.0. Fixtures 101 and 102 compare both
  with JasperReports.
- `new JREmptyDataSource(n)` with more than a million rows is an error: a count of billions took
  all the memory and ended the process, the HTTP server's included.
- A PDF417 barcode with `minColumns="0"` has one column, instead of ending in an internal error.
- Rust: `XlsxColumns::for_pages(height)` finds frozen panes on every page for code that makes the two
  passes itself; `pagination::UNPAGED_HEIGHT` is no longer a limit, nor used.
- **Page and column breaks** (`<break>`) end the page or column where they are, as in
  JasperReports: what is under them in the band goes on the next one. Before, the whole band
  printed and the page ended after it, and breaks in subreports did nothing. A break at the top of
  a page does nothing, and a report without pages ignores them (#284).
- **Table footers** that do not fit under the last row go on the next page without the column
  header above them, and the column footer prints once before them (#286).
- **Subreports and tables that start near the bottom of the page**, with room for their title or
  headers but no row, print those and their footers there and go on on the next page, instead of
  moving whole. `PAGE_NUMBER`, `PAGE_COUNT` and `COLUMN_COUNT` in a one-column subreport now
  count its own pages; they stayed at the first one's (#283).
- A band that ends at the bottom of the page with a subreport, a frame or a crosstab in it, and
  space under it that does not fit, takes one page more, as in JasperReports (#285).
- **HTML lists**: `type` (`a`, `A`, `i`, `I`) and `start` number ordered lists; the lines of an
  item after its first keep its indent in the PDF; empty items print no bullet. In DOCX, ODT,
  PPTX, CSV and XLSX their text is the one JasperReports writes: a list that starts a text comes
  after a line break, and only the first line of an item is indented (#276).
- When a title leaves no room for the page or column header, they start on the next page.
- An element that stretches with its band ends, where the page cuts the band, as far above the cut
  as it was designed above the band's bottom.
- **CSV**: an empty text has its row and its column, as in JasperReports. Before, a line with only
  empty texts was missing. A row with nothing at all in it is still not written.
- **XLSX**: a line inside a colored frame has a white cell unless its element is
  `mode="Transparent"`, as in JasperReports, where lines are opaque. Opaque white cells and cells
  without a background have separate formats, and the last column footers of a table with a table
  footer are in a frame of their own; neither changes how a sheet looks.
- **Thai, Lao, Khmer and Myanmar text breaks between words** (#36), found with the ICU project's
  dictionaries, instead of at guessed syllables (Thai, Lao) or wherever the line ended (Khmer,
  Myanmar). JasperReports breaks Thai this way when the Java runtime's own locale is Thai
  and the report sets `net.sf.jasperreports.export.pdf.force.linebreak.policy`; ferroreport does
  it always, and in the four scripts. Lines of reports in these
  scripts can change; text in others does not. The dictionaries add about 1.8 MB to the command
  line, the server and the Python and Java packages; the JavaScript package has ICU's smaller
  models (0.3 MB), so some of its lines can break elsewhere. For Rust users they are the features
  `dictionary-breaks` (on by default) and `model-breaks`.
- **`ferroreport serve` keeps less memory after many reports** (#97), where it is built with the
  GNU C library (`cargo install` on most Linux distributions; the downloads and the Docker image
  use another one): freed memory stayed in up to 8 arenas per processor, so a server that needed
  20 MB went over 700 MB in six minutes of load. It now uses one arena per processor, at least
  two, and gives large blocks back at once. The library's own settings (`MALLOC_ARENA_MAX`,
  `MALLOC_MMAP_THRESHOLD_`) are respected.
- **Tagged PDFs**: a table's cell that is only a text, without borders or a background, is a cell
  of the table for screen readers, with its link in it. It was a paragraph beside the table, which
  came out in pieces.
- `ferroreport_renders_in_flight` no longer counts forever a render that ended in an internal
  error (#97).
- `tools/soak.py` keeps the server busy for minutes with every fixture, format and way to ask, and
  fails when memory, open files, threads or disk grow; it runs once a week in CI (#97).

## 1.11.0

Native Office charts (opt-in), alternative text on pictures, and charts that describe
themselves in tagged PDFs. Charts stay pictures in Word, PowerPoint and Excel unless the
template asks otherwise, as JasperReports exports them, and no public Rust type or signature
changes.

- **Native Office charts, opt-in**: the report property `ferroreport.export.charts.native="true"`
  (in a `.ferro` template, `property ferroreport.export.charts.native true` under `report`) writes
  bar, stacked bar (vertical and horizontal), line, area, stacked area and pie charts (3D ones as
  their flat form) as Office charts (`c:chartSpace` parts) in Word (fixed and `--docx-flow`),
  PowerPoint and Excel. Word and PowerPoint carry the workbook with the data (*Edit Data* works);
  in Excel the data is inside the chart. Title, subtitle, series colors, title and legend colors,
  legend, axis titles, range limits, background colors and the value format (as an Excel number
  format) follow the template. Charts of other kinds (XY, meter, thermometer, Gantt, multiple
  axis), charts with a chart theme, a pie or legend label format or a legend background, and
  barcodes stay pictures. The PDF is unchanged.
- **Alternative text** (on by default): images, charts and barcodes get `descr` (`wp:docPr` and
  `pic:cNvPr` in Word, `p:cNvPr` in PowerPoint, `xdr:cNvPr` in Excel) from the element's
  `hyperlinkTooltipExpression` (`alt="..."` in `.ferro`); a chart without one is described by its
  title. This adds an attribute to existing pictures; nothing else about them changes.
- **Charts in tagged PDFs** are described by their `hyperlinkTooltipExpression`, else their title,
  instead of the fixed `/Alt (Chart)`; one with neither keeps it.
- **`.ferro` charts**: `title="..."` and `subtitle="..."` are the literal text of the chart's
  `titleExpression` and `subtitleExpression`; `alt="..."` describes the chart.
- In XLSX, `[Content_Types].xml` is now the last part of the package (the charts of every sheet
  have to be known to write it).
- Native pies label each section with its name, as the picture does; native value axes use
  `#,##0` (or `#,##0.00` for small decimals) when the template gives no format, as the picture does.
- Apart from the frame fix below, compared with 1.10.0 over every fixture and example in PDF, XLSX, DOCX, PPTX, CSV and HTML, the
  output is identical except for the version in the metadata, the `descr` attribute on pictures,
  the numeric `id` of XLSX pictures (derived from the length of the drawing, which `descr` grows)
  and the position of `[Content_Types].xml` in XLSX.
- A chart's description travels as a `PrintItem::Link` with an anchor of its own that no exporter
  writes (like the page-size marker); code that reads the items of a filled report through the
  public API will see it.
- Frames of top-aligned text and nested frames keep their bottom gap across page breaks.
  Extra space below the continued text could push later rows onto another page.

## 1.10.0

Word documents that flow as text, PowerPoint speaker notes, native tables and themes, Excel
formulas, filters, frozen panes, fitted columns and currency formats, reports without pages
(`isIgnorePagination`), fonts and page counts from npm in one call, and valid SpreadsheetML
styles (#298).

Compared with 1.9.0 on Linux (`tools/compat.py --old 1.9.0 --xlsx`), all 101 templates have
the same pages, pixels and CSV. Their workbooks differ only in how styles are written (the
valid form below): in `tools/compare_sheets.py`'s canonical form, every `styles.xml` and
worksheet is the same as in 1.9.0.

- **Word that flows** (`--docx-flow`, `Renderer::docx_flow`, `docxFlow` in npm and over HTTP,
  `docx_flow` in Python, or the template's `ferroreport.export.docx.flow`): paragraphs, texts
  tagged `h1` to `h6` with Word's *Heading 1* to *Heading 6* styles (so the navigation pane and
  a table of contents find them; `ferroreport.export.docx.toc` puts one at the start), Word lists
  (lines that start with a bullet or a number, and texts with `ferroreport.export.docx.list`),
  real Word tables for rows of texts with the same columns, their heading row repeated on each
  page, and pictures in their own paragraph. Such a document is filled as one page, unless
  `IS_IGNORE_PAGINATION` is false. Without the option, Word documents are laid out as before,
  like JasperReports' exporter.
- **PowerPoint:** `ferroreport.export.pptx.notes` on a text puts it in the speaker notes of its
  slide (a notes master and a notes page per slide that has notes);
  `ferroreport.export.pptx.tables` on the report writes rows of texts with the same columns as
  native tables (`a:tbl`), with each cell's fonts, colors, padding, borders and background;
  `ferroreport.export.pptx.theme.*` sets the colors, fonts, name and background of the slide
  master's theme, whose title and body text styles now use the theme's fonts.
- **Excel**, with JasperReports' properties: formulas (`net.sf.jasperreports.export.xls.formula`,
  fixed or from a `<propertyExpression>`; Excel works them out on opening), the autofilter
  (`...xls.auto.filter`), frozen rows and columns (`...freeze.row.edge` and
  `...freeze.column.edge` on an element of the first page, `...freeze.row` and `...freeze.column`
  on the report), columns as wide as their texts (`...auto.fit.column`, on the report or on
  texts), the number format of a cell (`...xls.pattern`) and numbers as numbers from the
  template (`...detect.cell.type`). Number formats made from Java patterns keep their quoted text
  and use the currency of the report's locale (`¤#,##0.00` in `es_DO` is `"RD$"#,##0.00`; it
  was `$#,##0.00`).
- **XLSX styles are valid SpreadsheetML (#298):** colors are written with their alpha
  (`FF336699`) and the properties of fonts and of rich text runs in the order of the schema, as
  the Open XML SDK's validator requires. They look the same: the comparison with JasperReports'
  workbooks (`tools/compare_sheets.py`, the unit tests) now compares both in one form.
- **Reports without pages:** `isIgnorePagination="true"`, or the `IS_IGNORE_PAGINATION`
  parameter (which wins), fills the report as one page as tall as its content, with the page and
  column headers once at the top and the column and page footers once under the last band, as
  JasperReports does, in every format. Report books keep their pages.
- **One call for the document and its pages:** `Renderer::render_document_json` and
  `render_report_document` return a `Rendered` (`bytes`, `pages`, `rows`); `renderDocument` in
  npm returns `{ bytes, pages, rows }`, and `render_document` in Python a dict. The HTTP API
  already says it in `X-Report-Pages`.
- **Fonts from npm and Python:** `render(..., { fonts: [{ family, data, bold?, italic? }] })`
  registers TrueType or OpenType fonts for that render (`fonts=[{"family": ..., "data": ...}]`
  in Python, with bytes or a path).
- **Office packages are checked without Office:** a test validates the structure of every DOCX
  (both layouts), PPTX and XLSX of the fixtures opened in Office and of a report with ñ,
  accents and RD$ amounts: every part well-formed with a content type and reached by a
  relationship, every relationship and `r:id` resolved, the root element each content type
  names, and the children of the elements Office is strict about in the schema's order.
- **pdftoppm font diagnostics (#299):** `tools/compat.py` keeps pdftoppm's font messages
  (`No display font for 'Symbol'`) with the template and the side whose PDF caused them, lists
  them under "Rasterizer diagnostics" and in `results.json`; `tools/poppler-fonts.conf` maps
  those fonts to the repository's DejaVu families for a reproducible setup on Windows, macOS and
  Linux (CONTRIBUTING.md).

Library changes: `Report` has `office` and `ignore_pagination`, `PrintDocument` has `office`,
`Element` has `hints` and `CellInfo` has `hints` (new public fields, like those earlier 1.x
releases added); the new module `ferroreport::office` holds the property names and settings,
and `ferroreport::pagination` the height a report without pages is filled on.

## 1.9.0

- Word and PowerPoint use the report's heading tags. Word keeps table rows together,
  orders cell borders and shading as the schema requires and uses valid half-point
  font sizes in empty cells. Repeated images have distinct drawing IDs while sharing
  a single media part. PowerPoint uses the first H1 on a slide as its title
  and exports line spacing as JasperReports does (#278). Runs no longer force US English.
- HTML lists keep their bullets, numbering and indentation in the exported cell text,
  including Word, PowerPoint, ODT, CSV and XLSX (#276). PDF still draws labels separately.
- [Windows Office checks and benchmarks](docs/office.md) cover ten pages and a
  1,000-row report. The release comparison tool also accepts release numbers on Windows x64.

Compared with 1.8.0 on Windows, 98 of 101 templates had the same PDF and CSV output.
The CSV of `63-paragraphs` and `96-html-empty-paragraphs` gained the missing list labels.
All three PDF pages of `97-frame-draw-borders` gained the borders described below.
No page count changed.

### Other fixes

- Frames with `borderSplitType="DrawBorders"` draw their bottom and top borders at page breaks
  as JasperReports does. The default remains `NoBorders` (#192).
- XLSX and ODS match JasperReports 6.20.6's report-book print setup and name only each part's
  first page, while keeping local links to later pages working (#292).
- `$P{REPORT_TIME_ZONE}.getID()` writes `GMT+0` as `GMT+00:00` and `GMT-0` as `GMT-00:00`, as Java does (#291).

## 1.8.0

Subreports laid out in columns and across, as JasperReports lays them out; summaries placed as
JasperReports places them with a last page footer and in subreports; page footers that show the
group that ended on the page; bands that move under a tall title instead of splitting; the
conditional styles of parent styles; the `default.timezone` and `default.locale` properties,
`REPORT_LOCALE` as a parameter and `$P{REPORT_TIME_ZONE}.getID()`; HTML line breaks as
JasperReports breaks them; paragraph spacing, indents, tab stops and line spacing in DOCX and ODT;
one XLSX and ODS sheet per report book part; and three `migrate` fixes. Eight of these came from
community pull requests, by four contributors. Every fixture and example of 1.7.0 renders as
before.

- XLSX and ODS export report books with one named sheet per part (#238).
- Reports use `net.sf.jasperreports.default.locale` from the template or a `jasperreports.properties`
  among the resources when no `REPORT_LOCALE` is given, ahead of `--locale` (#282).
- `$P{REPORT_TIME_ZONE}.getID()` now returns the zone ID, with custom GMT offsets
  written as `GMT±HH:MM` (#281).
- `migrate` also finds resources in the template's parent folder for paths like `sub/q1.jrxml` and `../q1.jrxml` (#273).
- DOCX and ODT write each text's paragraph settings as its paragraph properties, as
  JasperReports 6.20.6's exporters do: `spacingBefore` and `spacingAfter`, the first line, left
  and right indents, custom tab stops and the line spacing (single, 1.5, double, at least, fixed,
  proportional), from the element, its style, a conditional style or style properties. Until now
  both wrote fixed defaults, so these settings only reached the PDF and HTML. The default tab
  stops are 40 points apart in both, as in JasperReports (DOCX had 36, ODT the application's
  default) (#241).
- HTML text breaks lines where JasperReports does (its `HtmlEditorKitMarkupProcessor`, 6.20.6
  and 7.1.1): an empty `<p>` is a line break of its own (`<p></p>` is one empty line,
  `<p>x</p><p></p>` two lines), every `<br/>` but the last thing in the text breaks the line
  (`x<br/><br/>` is two lines, `<br/><br/>` one), and the line breaks at the end are kept, so
  stretching HTML texts are as tall as in JasperReports. A text that is a single line break is
  one line high in styled and HTML markup too, as in plain text. Fixture 96 (#266).
- The report property `net.sf.jasperreports.default.timezone` (in the template, or in a
  `jasperreports.properties` among the resources) sets the time zone a report fills in when it is
  given no `REPORT_TIME_ZONE`, as in JasperReports 6.20.6 and 7.1.1. It wins over `--time-zone`
  (`Renderer::time_zone`), which stands for the machine's zone; an empty value names none, and a
  zone Java does not know is GMT, with a warning. A parsed report keeps it as the default of a
  hidden parameter of that name (`format::zone::DEFAULT_TIME_ZONE`), which `doctor`, `serve`'s
  `/inspect` and the bindings leave out of the template's parameters (#265).
- Conditional styles of parent styles apply: an element evaluates the conditional styles of its
  style and of every parent, and those that apply are consolidated as JasperReports does (from
  the topmost parent down, each style's own attributes and then its conditional styles, the
  first one declared winning), so a style's own attribute still wins over a parent's
  conditional style. Before, only the conditional styles of the element's own style applied,
  and of two that applied the last one declared won. An element combines up to 6 conditional
  styles (4 before); fixture 91 (#263).
- A subreport's summary that fits the page, but not together with the subreport's column and
  page footers, now goes alone on the next page, as in JasperReports (#260): the footers end the
  page before, and the summary's page has no column header, column footer or page footer (with
  `isSummaryWithPageHeaderAndFooter`, the page header above it and the page footer right under
  it). Before, the column header was printed again above it and the column and page footers
  under it, with `null` page totals. Such a subreport without page totals is filled again for
  that page only. Fixture `93-subreport-summary-next-page`, identical to JasperReports 6.20.6
  and 7.1.1.
- A summary in a report with a last page footer goes where JasperReports puts it (#201). It stays
  under the detail when it fits above the column footer and the last page footer, which then end
  that page even when the summary goes on over the next pages (the page footer was printed
  there). One that only fits above the page footer stays with the page footer, and the last page
  footer gets a page of its own with the page and column headers. One that does not fit starts
  the next page after the last page footer, or, where the last page footer does not fit under
  the detail, after the page footer, the next page then having the page header and the last page
  footer. With `isSummaryWithPageHeaderAndFooter`, the summary's pages take the page footer and
  its last page the last page footer, on a page of its own with the page header when the summary
  ends too low for it. Checked against JasperReports 6.20.6 and 7.1.1 with fixture
  `92-summary-last-page-footer` and 25 variations of it.
- Summaries with `isSummaryWithPageHeaderAndFooter` no longer print the column header and column
  footer on the pages they go on over (only the page header and footer), and a summary that does
  not print (`printWhenExpression` false) with `isSummaryNewPage` no longer leaves an empty page,
  as in JasperReports 6.20.6 and 7.1.1.
- A page that ends between a group's footer and the next group's header (the header does not
  fit, `isStartNewPage`, `minHeightToStartNewPage`) now ends with the group that ended there, as
  JasperReports 6.20.6 and 7.1.1 end it: texts with `evaluationTime="Group"` in the page and
  column footers show that group (they showed the next one), and the footers' other texts its
  values and last record (they showed the next group's first record and its variables starting
  again) (#197).
- A band that does not fit under the title now goes to the next page as JasperReports moves it,
  instead of splitting there: the title counts as something on the page, as a band printed
  before does (the page and column headers still do not). This applies to detail bands (a 230
  point title followed by a 280 point band holding a table: page 2 on, not page 1), group
  headers that do not fit or whose `minHeightToStartNewPage` is not left, and rows of
  `printOrder="Horizontal"` reports. Also, a band with `splitType="Immediate"` whose first
  element does not fit where it would start now goes to the next page whole, as in
  JasperReports, rather than leaving an empty piece of itself on the page (#200).
- `REPORT_LOCALE` supplied as a parameter controls number and date formatting, taking
  precedence over the renderer or CLI locale, including in nested reports (#264).
- `migrate` looks in the parent folder for resources when a template is named from the working directory (#206).
- Quoted template imports that name neither a `.ferro` nor a `.jrtx` file are rejected with their
  line number, by `migrate` (which wrote invalid JRXML for them) and by `render` (which ignored
  them, so their styles never loaded) (#204).
- Lists sliced with `subList(from, to)` can supply rows to bean and map collection data sources.
  Invalid slice bounds report the same exception kinds as Java's ArrayList (#261).
- Subreports with several columns (`columnCount` 2 or more) put their rows in columns side by
  side, as JasperReports does: a column fills down to where the page ends, then the next one
  starts at the top, each with its column header, its column footer and its Column totals
  starting again; the column footers print level with each other right under the content, and
  the subreport's page footer under them. The subreport is filled a page at a time with the room
  the report it is in has for it on each page. Before, all the rows went in one column (#259).
- Subreports with `printOrder="Horizontal"` are filled as JasperReports fills a report across:
  their detail bands keep their designed height (a stretching text is cut at the band's bottom,
  rows stay level) and each column gets its column footer. Before, they were filled like
  horizontal lists, so cells grew and rows with several detail bands came out staggered (#226).
- Reports filled across (`printOrder="Horizontal"`) with several detail bands: a band that does
  not fit the rest of the page goes on at the top of the next page, in the same column, the
  record's earlier bands staying where they are and the record counted in the page it started
  on, as JasperReports does. Before, the whole record moved to the next page.

## 1.7.0

Dates in the report's time zone (`REPORT_TIME_ZONE`, `--time-zone`), with daylight saving and the
zone names in each supported locale; the ISO currency code for `¤¤`; chart titles at the bottom,
left or right without a theme; subreports that print their column footer on every page; box
pens resolved side by side in JasperReports' order; each text keeps its own paragraph settings;
empty stretching texts keep their height; chart settings that can no longer leak between
reports parsed in one process (`ferroreport serve`). Every fixture and example of 1.6.0 renders
as before.

- Number patterns: a doubled currency sign (`¤¤`) prints the ISO 4217 code of the requested
  locale's currency, as Java does (`EUR 1.234,50` in de_DE, `NGN` in en_NG, `XXX` for a tag
  without a currency) (#252, #254 by @stan270).
- Charts: the title's `position` (Bottom, Left, Right) is honoured without a chart theme too
  (#244, #255 by @stan270).
- A band taller than the page whose last element is a split frame no longer leaves an empty
  page after it (#242, #256 by @stan270).
- Chart settings that `ChartElement` has no field for (the chart theme, the title's position,
  `foregroundAlpha`, `renderType`, a meter's `shape`, a high-low chart's open and close ticks)
  now travel with the parsed chart instead of a table shared by the whole process, so two
  reports parsed in one process (`ferroreport serve`, say) with otherwise identical charts no
  longer draw with each other's settings. A chart with any of them keeps them in
  `dataset.increment_when`, as `model::CHART_SETTINGS` describes (#246).
- Subreports that go on over several pages print their column footer on every page, right
  under the last row that fits and above the subreport's page footer, with the values of that
  page (running totals so far, the page's and the column's totals), as JasperReports does; room
  is kept for it, so each page holds the rows JasperReports puts there and the summary lands
  on the same page. Floating column footers (`isFloatColumnFooter`) print the same way. Before,
  the column footer printed only at the very end of the subreport (#198).
- Text elements that differ only in their paragraph settings (indents, tab stops,
  `spacingBefore`) each keep their own: two `$F{note}` fields of the same font, size, alignment
  and line spacing, one with a left indent and tab stops, were both printed with the settings of
  the one parsed last (#240). The settings now go with each element, through conditional
  styles, style properties, fields evaluated later and texts that continue on the next page.
  Fixture 85.
- The sides of a box (`topPen`, `leftPen`, `bottomPen`, `rightPen`) take each of their attributes
  (width, style and color) in JasperReports' order: the element's side pen, the element's box
  pen (`<pen>`), then its style's side pen, its style's box pen, and the same in the style's
  parents. An element with only a box pen now draws it on every side even when its style sets
  a side pen (before, the style's side pen won); a style's box pen comes before its parent's
  side pen. A conditional style that applies still merges the style and its parents pen by pen
  first, and style properties (`net.sf.jasperreports.style.box.*`) go into the element's own
  pens, as in JasperReports. A side without a color is drawn in the style's forecolor (the
  parent's first) before the element's own, as JasperReports draws it (#223).
- Dates are written in the report's time zone, `REPORT_TIME_ZONE`, instead of always in UTC
  (#236). Give it as a parameter (`{"REPORT_TIME_ZONE": "America/Santo_Domingo"}`, also in the
  HTTP API's `params`), with `--time-zone` or with `Renderer::time_zone`: a tz database name, one
  of Java's three-letter IDs (`PST`, `EST`) or an offset (`GMT-04:00`); an ID ferroreport does
  not know stops the render. `z`, `zzzz`, `Z` and `X`, and the `long` and `full` time styles,
  write the zone's name in the report's locale and its offset, daylight saving time included, as
  Java 21 does: `12:30:45 PM AST`, `hora estándar del Atlántico`, `-0400`, `+05:30`. The names
  are Java's for every zone and every supported locale. `new Date()`, `new Date(millis)` and
  milliseconds since 1970 in the rows are written on the zone's clock; dates in the rows are taken
  as written on that clock, as JasperReports reads them on a machine set to that zone. Subreports,
  tables and lists inherit the zone. Checked against JasperReports 6.20.6 and 7.1.1 on Java 21
  for 21 zones (half-hour and 45-minute offsets, southern-hemisphere and 30-minute daylight
  saving, Europe/Dublin) in 16 locales. UTC stays the default: nothing changes without a zone.
- A stretching text field (`textAdjust="StretchHeight"`, `isStretchWithOverflow="true"`) with
  no text to print keeps its designed height, as in JasperReports 6.20.6 and 7.1.1: an empty
  value, null with `isBlankWhenNull`, and styled or HTML markup with no text in it, such as
  `<style isBold="true"></style>`, `<b></b>`, `<b> </b>` or a lone `<br/>`. It grew to the
  height of one line (a 9-point field in 8-point DejaVu Sans became 10 points), pushing the
  elements floating under it and its band down. A text that is a single line break (`\n` or
  `\r\n`) now stretches to one line, as in JasperReports, instead of two. Spaces, a tab and null
  printed as `null` still take a line (#227).

## 1.6.0

Report books (`sectionType="Part"`) with a table of contents; chart themes, built in and XML
(`.jrctx`); style properties and colors from expressions (`net.sf.jasperreports.style.*`,
`java.awt.Color`); crosstabs that read the report's variables and honour
`incrementWhenExpression`; the locale's date and time styles in patterns (`medium,hide`),
localized era names, scientific notation, Java's data for every English region, Japanese and
German in Italy; page and column variables of tables and subreports that restart at the page
breaks, with their Report-time totals right on every page; page and column footers that keep
their height, frames that move whole to the next page, `spacingBefore`; TIFF fax, old-style JPEG
and LZW tiles that 1.5.0 refused; long tables and subreports split in linear time (20,000 rows:
0.6 to 3.8 s instead of 17 to 84 s). Every fixture and example of 1.5.0 renders as before, except
fixture 61's XLSX, which now matches JasperReports' workbook.

- Images inherit alignment and scaling from their styles, including parent and conditional
  styles, while keeping their own attributes and style property overrides (#222).
- Reports in German for Italy (`de_IT`) now print Austrian month names such as `Jänner` and
  `Jän.` while retaining German number formatting (`1.234,50`).
- Text field patterns that name the locale's date and time styles, as JasperReports reads them,
  print the date in those styles instead of `Date.toString()`: `medium,hide` is `Jul 4, 2016` in
  en_US and `4 jul 2016` in es_DO, `short,short` is `7/4/16, 12:00 AM`, `hide,long` the time
  alone. Each part is `short`, `medium`, `long`, `full`, `default` (medium) or `hide`, in any
  case; one word is both the date's and the time's style. The patterns are Java 21's
  (`DateFormat.getDateTimeInstance`, `getDateInstance`, `getTimeInstance`) for every locale
  ferroreport has data for, checked against JasperReports 6.20.6 and 7.1.1 for all of them;
  en_PK, en_BZ and en_MT take their own medium and long dates. JasperReports' LateOrdersReport
  sample now comes out the same on its 17 pages (16 of them differed) (#224).
- `zzzz` in a date pattern names the report's time zone, UTC, in the locale's language, as Java
  does (`Koordinierte Weltzeit`, `temps universel coordonné`, `hora universal coordinada`...);
  it was always in English. `z` stays `UTC`.
- Report books (`sectionType="Part"`): the `<part>`s of a book (`<p:subreportPart>`, in JRXML 6
  and 7) were ignored and the book came out as a blank page, while `doctor` said everything was
  supported. Each part now fills its report on pages of its own, with its own page size,
  orientation and page numbers, in the order JasperReports fills them: group headers before
  their first row is added, the detail with each row, group footers with the group's last row,
  and parts evaluated at `Report` or `Group` time when the report or group ends, in their place.
  A part named by `net.sf.jasperreports.bookmarks.data.source.parameter` gets the bookmarks of
  the parts after it as its rows (`level`, `label`, `pageIndex`), which is how a table of
  contents at the front lists them; `MASTER_CURRENT_PAGE` and `MASTER_TOTAL_PAGES` count the
  pages of the whole book. JasperReports' `book` and `tableofcontents` samples now render as
  JasperReports 6.20.6 renders them (they differed on 99% and 96% of their first page), and so
  does the new fixture 79-report-book (a cover, a table of contents, two chapters and a
  landscape summary). PDF pages take the size of their part. `doctor` names the parts and says
  what is still missing: XLSX and ODS put every part on one sheet, where JasperReports gives
  each part a sheet of its own (#122).
- An element with a `bookmarkLevel` but no anchor name is listed by a book's table of contents
  with its text, as in JasperReports; it still makes no PDF bookmark (#122).
- Paragraph spacing: `<paragraph spacingBefore="..." spacingAfter="..."/>` on a text element
  or a style (inherited from parent styles, and set by conditional styles), the style
  properties `net.sf.jasperreports.style.paragraph.spacingBefore` and `spacingAfter`, fixed and
  from an expression, are read (they were ignored). As in JasperReports 6.20.6 and 7.1.1, the
  space before is added once, above the first line of the text, not before each paragraph: in
  plain, styled and HTML text, with tab stops and indents, rotated, and again above the rest of
  a text continued on the next page. It counts in the height a stretching text takes, in how
  many lines fit and in where middle and bottom aligned lines sit. The space after changes
  nothing in the PDF, as in JasperReports, whose fill and PDF exporter do not use it; it is
  kept, and `.ferro` templates and JRXML 7 keep both. A conditional style that changes only the
  paragraph settings (spacing, indents, tab stops) of an element now applies to the rows where
  its condition holds: before, the settings of one variant were used for every row. New
  fixture `82-paragraph-spacing`, identical to JasperReports 6.20.6 and 7.1.1 (#221).
- A frame whose own height does not fit the rest of the page moves whole to the next page, as
  JasperReports 6.20.6 and 7.1.1 do (#166). Before, it was split there: a frame pushed down by a
  text that stretched above it, or beside a text in a band with `splitType="Immediate"` that
  starts at the page's bottom, printed its first lines at the bottom of the page (or, with
  padding, an empty part of the frame) and the rest on the next page without its top border.
  A frame that fits and whose contents then stretch past the page's end still splits, and so
  does one taller than the page, on a page with nothing else on it; such a frame now ends there
  once all its contents are printed (before, rendering never finished: the empty rest of the
  frame went on to a new page again and again). JasperReports itself prints nothing of a frame that fits only by its top and
  bottom padding and continues it on the next page without its top border and without the
  contents that would have fitted; ferroreport moves that frame whole, with all its contents.
  `61-summary-split` exports the same workbook as JasperReports now (a borderless frame no
  longer leaves a 2-point row at the end of its first page); its PDF and every other fixture
  and example render as before. New fixture `83-frame-move-next-page`, identical to 6.20.6 and
  7.1.1.
- Chart themes: a chart's `theme`, or `net.sf.jasperreports.chart.theme` in the report's properties
  or a `jasperreports.properties` among the resources, now changes how the chart is drawn. The
  themes of jasperreports-chart-themes (`eye.candy.sixties`, `aegean`, `generic`,
  `default.spring`) are built in, and XML chart themes (`.jrctx`) are read from the resources,
  where a `jasperreports_extension.properties` registers them
  (`net.sf.jasperreports.xml.chart.theme.<name>=themes/mine.jrctx`). Drawn: chart backgrounds
  (gradients too), borders and padding, series colors and bar gradients, the fonts, colors,
  places and alignment of the title, subtitle and legend, legend frames, plot backgrounds and
  outlines, grid lines, axis lines, tick marks, label fonts, label rotation and tick counts. What
  the template sets on the chart still wins over the theme, as in JasperReports. Not drawn: the
  round dial meters of `eye.candy.sixties` and `aegean` (meters keep the default look, without
  the chart's background), and background images, title backgrounds and series strokes of XML
  themes; `doctor` names what a template's theme uses of these, and a theme that is not found
  (drawn with the default look). JasperReports' `chartthemes` sample (`AllChartsReport`, theme
  `eye.candy.sixties`) now differs from JasperReports 6.20.6 in 0.4 to 10% of the ink of each
  page with bar, pie, area, line and XY charts instead of 86 to 91% (the meter page stays at
  94%); fixture `80-chart-themes`, the same bar and pie charts with `eye.candy.sixties`, `aegean`
  and an XML theme, in 13.5% instead of 73% (#127).
- Tables and subreports over several pages: their texts with `evaluationTime` Report, Page,
  Column, Group or Auto show, on every page, the value of the moment they wait for, as
  JasperReports 6.20.6 and 7.1.1 print them. In one whose page or column variables start again
  at the page breaks (#195), they are evaluated when it ends, from the fill of it that makes all
  its breaks: a page total printed with `evaluationTime="Report"` in a table over three pages
  read 389, 263 and 87 and now reads 87 on all three; with `Page` or `Column` in its rows it
  read, on the pages before the last, the total from that page to the end, and now that page's
  own; with `Group`, it is now the value where the group ends. One without such variables but
  with `Page` or `Column` texts outside its page footer is now filled the same way: a running
  total printed with `evaluationTime="Page"` in its rows read the final 389 on all three pages,
  and now 126, 302 and 389. When pages are written as they are filled, one that shows such a
  text may wait in memory for the table or subreport to end. New fixture
  81-deferred-split-content; every other fixture and example renders as before, byte for byte
  (#214).

- PDF forms: evaluate `pdf.field.*` property expressions when filling text elements, including
  deferred fields, so expression-derived values, types and options reach the form (#220).
  Deferred field and style properties also survive bands continuing on another page.

- Faster: a table, list or subreport that goes on over many pages no longer copies what it still
  has to print on every page, nor lays all of it out once a page only to measure it, so the time
  grows with the rows instead of with their square. On a 2-core machine, a 20,000-row table over
  1,177 pages renders in 0.7 s instead of 20 s, with column footers that change from page to page
  in 1.3 s instead of 45 s, and with variables reset on each page in 3.8 s instead of 84 s; a
  subreport of 20,000 rows in 0.6 s, 1.5 s and 2.6 s instead of 17 s, 38 s and 67 s. The output
  is the same, byte for byte. `tools/bench_split.py` times these cases at 1,000, 5,000 and 20,000
  rows (#199).
- Date patterns use Java 21's localized BC/AD names for `G`, including Spanish regional
  differences, instead of always writing `AD`. Other date fields and the public `Locale`
  fields are unchanged (#209).

- `DATERANGE("WEEK")` and shifted weeks use the requested locale's region, even when its
  formatting data comes from another locale (`en_FR`, `pt_AO`, `ja_DE`...). Other number/date
  formats and the public `Locale` fields are unchanged (#208).
- Style properties (`net.sf.jasperreports.style.*`) on elements, fixed (`<property>`) and with
  an expression (`<propertyExpression>`, inside `<reportElement>` in JRXML 6, in `<element>` in
  JRXML 7 and `.ferro`), style the printed element over its own attributes, its style and its
  conditional styles, as JasperReports' `PropertyStyleProvider` does: `mode`, `backcolor`,
  `forecolor` (borders and pens without a color of their own follow it), `radius`,
  `scaleImage`, `hTextAlign`, `vTextAlign`, `hImageAlign`, `vImageAlign` (and `hAlign`,
  `vAlign` in JRXML 6, which 7 no longer reads), `rotation`, `markup`, `pattern`,
  `isBlankWhenNull`, the font (`fontName`, `fontSize`, `isBold`, `isItalic`, `isUnderline`,
  `isStrikeThrough`, `pdfFontName`), `pen.*`, `box.padding` and the side paddings, `box.pen.*`
  and the side pens, and `paragraph.lineSpacing`, `lineSpacingSize`, `firstLineIndent`,
  `leftIndent`, `rightIndent` and `tabStopWidth`. An expression is evaluated when the element is
  filled, with the value of a text field whose `evaluationTime` is not `Now` (background and
  borders included); a frame keeps the look it had the first time, as in JasperReports 6.20.6
  and 7.1.1. Not applied: `fill`, `pdfEncoding` and `isPdfEmbedded`, which change nothing
  ferroreport draws. JasperReports' `crosstabs/OrdersReport`
  sample, whose cells color themselves by their number of orders, now comes out the same as in
  JasperReports 6.20.6 (it differed in 19.2% of its page). Fixture 77 (#113).
- Expressions: `new java.awt.Color(r, g, b)` (and with alpha, an RGB number or float
  components), `Color.RED` and the other named colors, and `JRColorUtil.getColorHexa`,
  `getCssColor` and `getColor`; a color is its `#RRGGBB` text.
- `doctor` names an element `<propertyExpression>` whose value is not used: one for a property
  ferroreport reads only when fixed (`net.sf.jasperreports.export.pdf.field.*`,
  `text.truncate.*`, `print.keep.full.text`, `export.accessibility.tag`), and a style property
  expression it cannot read (left out, where before any element property expression was
  ignored without a word).
- `.ferro` templates write an element's properties before its pen and paragraph, as JRXML 7
  does, so a rectangle with properties and a pen reads back the same after a round trip through
  JRXML.
- Crosstabs over the report's own rows take each row in as the report fills, as JasperReports
  does: their bucket and measure expressions read the report's variables as they were on that
  row (`$V{DeliveryDelay}`), where they used to stop the render with "variable cannot be used in
  crosstab buckets or measures" (#111). The `incrementWhenExpression` of a crosstab's dataset
  is applied (only rows where it is true are counted), for crosstabs over a subdataset too, whose
  buckets, measures and `incrementWhenExpression` can read the subdataset's variables. A
  crosstab dataset with `resetType="Group"` (or `"Page"`, `"Column"`) starts over with its group,
  so a crosstab in a group footer shows that group's rows only, and `isDataPreSorted="true"`
  keeps the buckets in the order the rows come in. A crosstab in a group header, the title or
  the page header no longer counts the row that has not been reached yet. `First` measures total
  up as JasperReports does: the first bucket in print order, not the first row read.
  JasperReports' `crosstabs/LateOrdersReport` sample now renders, 17 pages as JasperReports
  6.20.6 prints it, with the same crosstab (5664 hours and 37 late orders in the TOTAL row);
  its other pages still differ in their dates (`pattern="medium,hide"`). New fixture
  `76-crosstab-report-variables`, identical to JasperReports 6.20.6 and 7.1.1.
- Middle and bottom aligned text sits where JasperReports puts it when the lines it measures
  while filling are not the lines it prints: the printed lines are aligned (and spaced) in the
  height of the fill-time lines, as JasperReports' PDF exporter does. Text without a font name is
  measured in DejaVu Sans and written in Helvetica, so `entire workbook` in 94 points is two lines
  when measured and one when printed, and sat half a line lower than in JasperReports; a word cut
  between characters can leave a closing quote alone on a fill-time line (`"UpsideDown"` in 90
  points of DejaVu Sans 14). JasperReports 7.1.1's `xlsfeatures/ExcelNames` (8.0% of its page
  differed) and `rotation/RotationReport` (1.3%) samples now come out the same, and the new
  fixture `78-fill-measured-valign` is identical to 6.20.6 and 7.1.1 (#117).
- Number patterns support scientific and engineering notation (`0.###E0`, `00.##E0`,
  `##0.#####E0`), with HALF_EVEN rounding and locale exponent separators, including
  `e` for en_AU and en_SI and `×10^` for en_SE (#215).

- `migrate` looks for a template's pictures, imports, styles, subreports and font extensions in
  the same folders, in the same order, in every step: the template's folder, its parent and every
  `--resources` folder. Before, the ferroreport render of `--jasper` skipped the parent folder,
  JasperReports read only the template's folder, and writing a `.ferro` template as JRXML (for
  `--jasper` and `--to jrxml`) read imports only from below the template's folder, so a template
  whose resources were in its parent folder or in `--resources` passed the check but was not
  compared (#157).
- Tools: `tools/compat.py --base` also compares with the build of the commit a branch starts
  from, and the report lists first what changed since it, then the changes since the release,
  each marked as already on the base or not. Pull requests now run it against their base commit
  as well as the latest release, so the report shows what the pull request itself changes, not
  again every change already on main (#143). A template whose comparison fails (a PDF that
  `pdftoppm` cannot read, say) is listed under "Failed templates" instead of losing the whole
  report, and a release that lacks `SHA256SUMS`, the archive for this platform or the binary in
  it is named in the error.
- Locales: Japanese, `ja` and `ja_JP` (the new `locale::JA` and `locale::JA_JP`), with Java 21's
  data instead of en_US's: month names `1月` to `12月`, day names `土曜日` and `土`, `午前`/`午後`,
  `2026/09/05 14:07` for a date without a pattern and `10:30:15 UTC` for `TIME()`. Other `ja_`
  tags (`ja_US`) are written as `ja`, as in Java. British English (`Sept`, `05/09/2026, 14:07`)
  comes with the English regions below. All 1,677 `ja` tags were compared with Java 21.0.13
  (numbers, dates, `TIME()`, `DATERANGE("WEEK")`); ja and ja_JP match on every value, the other
  tags on everything but the first day of the week of some regions (#190).
- Locales: the English regions are written with Java's data for each instead of en_US's:
  separators and grouping (`-1.234.567,50 €` for en_DE, en_AT, en_NL, en_BE, en_DK and en_SI,
  `-1’234’567.50 CHF` for en_CH, a no-break space between groups for en_FI, en_SE and en_ZA),
  `Sept` for September's short name (`June` and `July` too in en_AU), `am`/`pm` (`a.m.`/`p.m.` in
  en_CA and en_IE), the short date and time of a date without a pattern (`05/09/2026, 14:07` for
  en_GB, `2026-09-05, 14:07` for en_SE), `TIME()` without a pattern and the first day of
  `DATERANGE("WEEK")` (Monday in en_GB, Saturday in en_AE). The new `locale::EN_GB` formats en_GB
  and the regions Java writes as it (en_150, en_IM, en_NG...). Generated with Java 21.0.13 for its
  107 `en` locales; every one of them now prints what Java prints (6 number patterns on 4 values,
  11 date formats on 12 dates, `TIME()` and `DATERANGE("WEEK")`), and so do the 1,570 other `en`
  tags checked (every two-letter and three-digit region), except the first day of the week of the
  regions Java has no English data for (en_FR starts on Sunday, as en_US, Java on Monday) (#183).
- Locales: Portuguese tags Java has no data for (`pt_US`, `pt_ES`, `pt_JP`...) are written with
  `pt`'s data, Brazil's, as Java writes them: `-1.234.567,50`, `sáb. 5 set. 2026`, `2:07 PM`
  (they took pt_PT's: `-1 234 567,50`, `sábado`, `2:07 da tarde`). pt_AO, pt_CH, pt_CV, pt_GQ,
  pt_GW, pt_LU, pt_MZ, pt_ST, pt_TL and pt_FR, whose data in Java is Portugal's, keep pt_PT's.
  `pt_MO` has its own data: pt_PT's with a 12-hour clock in the short date and time
  (`05/09/26, 2:07 da tarde`) and in `TIME()`. All 1,677 `pt` tags (every two-letter and
  three-digit region) were compared with Java 21.0.13: numbers, dates, `TIME()` and
  `DATERANGE("WEEK")`; the one difference left is the first day of the week of a tag formatted
  with another's data (pt_AO starts on Sunday, as pt_PT, where Java starts on Monday) (#182).
- Images: TIFF files compressed as CCITT fax by modified Huffman runs (compression 2) or Group 3
  (compression 3, one- or two-dimensional coding, with end-of-line codes byte-aligned or not,
  bytes filled from either end), and with old-style JPEG (compression 6: one JPEG stream for the
  whole image, or strips with the tables in the directory; gray or YCbCr) are drawn; 1.5.0
  refused them. Fax pages come out pixel for pixel as JasperReports 7.1.1 draws them (7 test
  files); old-style JPEG within 3 levels, but for 4 samples where the colors stored at half size
  change sharply at the image's edge (up to 16). Fax and old-style JPEG tiles are still refused.
  New dependencies `fax` (MIT) and `zune-jpeg` (MIT, Apache-2.0 or Zlib), both already used by
  the `tiff` crate (#175).
- Images: TIFF files with tiles that each hold one color (separate color planes) are drawn when
  the tiles overhang the image's edge; 1.5.0 refused them, since the `tiff` crate (0.11) stops
  on an assertion reading them. They are read tile by tile, and their pixels match those
  JasperReports 7.1.1 draws for 8-bit RGB and 16-bit RGB with alpha test files (#174).
- Images: LZW-compressed TIFF tiles are always read. 1.5.0 refused some tiled files with "no lzw
  end code found" (a 24×20 16-bit gray image in 16×16 tiles, for one), depending on their
  pixels: the `tiff` crate (0.11.3) decompresses tiles a row at a time where they overhang the
  image or the image is more than one tile wide, and its LZW decoder (`weezl` 0.1.12) can stop
  near the end of a tile. ferroreport now decompresses every LZW strip and tile in one piece
  before the crate reads it, with any predictor (horizontal differences or floating point), at
  every bit depth, in one plane or separate planes. Of 7,020 generated test files (LZW with
  each predictor and bit depth, tiles and strips, overhanging or not), 654 tiled ones were
  refused and now all are read with the same pixels as the same images stored uncompressed.
  Eight small ones are kept as tests: six match what JasperReports 7.1.1 draws, and two that
  JasperReports refuses (16-bit samples with the predictor of differences, and the
  floating-point predictor) match what it draws for the same samples without the predictor.
  `weezl`, already used by `tiff`, is now a direct dependency (MIT or Apache-2.0) (#210).
- Page footers keep their designed height, as in JasperReports 6.20.6 and 7.1.1 (#191). A text
  with `StretchHeight` in a page footer or last page footer made the band grow into the page's
  bottom margin, and what stretches with the band grew with it (a 16 pt `ContainerHeight`
  rectangle in a 20 pt footer came out 38 pt tall, down to the page's edge, under a four-line
  text). Now, as JasperReports fills it, the band stays as designed: a stretching text keeps the
  lines that fit above the band's bottom, elements that stretch with the band keep their size,
  and an element pushed below the bottom (a floating one) is not printed. The same goes for the
  page footer of a subreport and for a table's column footers on the pages the table continues
  past (they are its page footer): a long text there is cut, and a column group's footer cell
  floating below it is left out. In a table with a table footer, the column footers after its
  last row print in a group footer, which grows, as before. Footers whose content fits render as
  before; no other fixture or example changed. New fixture `72-page-footer-no-stretch`: the same
  pixels as 6.20.6 and 7.1.1.
- Column footers keep their designed height too, as in JasperReports 6.20.6 and 7.1.1, which
  fill them as they fill page footers (#211). A text with `StretchHeight` in a column footer made
  the band grow, over the page footer when the column footer sits at the column's bottom, and
  what stretches with the band grew with it. Now a stretching text keeps the lines that fit above
  the band's bottom, elements that stretch with the band keep their size, and an element pushed
  below the bottom (a floating one) is not printed: in every column of a multi-column report,
  with `isFloatColumnFooter` (right below the column's last row) or without, and in subreports.
  The template of `72-page-footer-no-stretch` with its page footer as a column footer was 31% of
  ink off and is now the same pixels as 6.20.6 and 7.1.1. Column footers whose content fits
  render as before; no other fixture or example changed. New fixture
  `74-column-footer-no-stretch`: the same pixels as 6.20.6 and 7.1.1.
- Reports with `printOrder="Horizontal"`: detail bands are laid out by the rules JasperReports
  6.20.6 and 7.1.1 use for them, those of the page footer (`fillFixedBand`), not those of a band
  split at a page break (#212). They did not grow before either, but a text that did not fit took
  the band's room down to its bottom, so an element floating below it was left out and a
  `ContainerBottom` rectangle stretched down to the bottom; and a band whose blank lines were
  removed (`isRemoveLineWhenBlank`) made its row shorter. Now a stretching text keeps the lines
  that fit and is as tall as they are, what floats below it moves down by that much and prints
  when it fits, what stretches with the band keeps its size, and each band takes its designed
  height in the row. Reports whose detail texts fit render as before; no other fixture or
  example changed. New fixture `75-horizontal-detail-no-stretch`: the same pixels as 6.20.6 and
  7.1.1 (57% of ink off before). Subreports with `printOrder="Horizontal"` are not filled this
  way yet.
- Tables and subreports: variables with `resetType="Page"` or `resetType="Column"` start again
  where the report they are in breaks the page or the column, in their detail rows, column
  footers, page footers and summaries alike, as JasperReports 6.20.6 and 7.1.1 print them. A
  page total in a table over three pages read 126 / 302 / 389, the running total, and now reads
  126 / 176 / 87. Such a table or subreport is filled again where it is cut; the cuts after its
  second page are foreseen, so a long one is filled a few times in all, not once per page. A
  list's variables run on over the breaks, as in JasperReports. New fixture
  73-page-reset-totals; every other fixture and example renders as before (#195).

## 1.5.0

**Security:** `ferroreport serve` started with `--db` let a client run SQL of its choosing on the
server's database through the `resources`, parameters or rows of a request for a `--templates`
template (versions 1.0.0 to 1.4.0;
[GHSA-9q96-5rcq-q28p](https://github.com/cristianEncarnacion/ferroreport/security/advisories/GHSA-9q96-5rcq-q28p)).
Upgrade if you run `serve --db`; `render --db` and servers without `--db` were not affected.

WebP and TIFF images; frames that place their children inside their padding; tables and lists
with their style's box; summaries whose tables, lists and subreports go on over the next pages;
table column footers with the running total at each page break; all seven `stretchType`s
measured against element groups as JasperReports measures them; a locale that borrows another's
data keeps its own name, bundles and currency sign, and tags are read whatever their case;
standalone month names; `migrate --jasper` starts Java in en_US and UTC and reports every
template it could not compare; a threat model in SECURITY.md. Every fixture and example of 1.4.0
renders as before.

- `migrate --jasper`, `tools/oracle/run.sh` and `tools/samples.py` start Java in the en_US
  locale (with UTC, as before), so `new SimpleDateFormat("MMMM")`, `String.format("%.2f", ...)`
  and the like no longer differ on a machine set to another language. Thanks to @tony88pisa (#84).
- Docs: added a [Threat model](SECURITY.md#threat-model) section to `SECURITY.md` (trust
  boundaries, protections tied to code and tests, out-of-scope items, and default limits by entry
  point), linked from the README (#107).
- Styled text: the color names `green` and `orange` are Java's (`#00FF00`, `#FFC800`), as
  JasperReports draws them, not CSS's (`#008000`, `#FFA500`). HTML markup (`<font color>`) reads
  the names JasperReports' HTML processor reads, the sixteen HTML colors and `orange`: `green`
  stays `#008000`, `orange` is `#FF8000` (was `#FFA500`), `lime`, `navy`, `purple`, `silver`,
  `maroon`, `olive`, `teal`, `aqua` and `fuchsia` now color the text, and `cyan`, `magenta`,
  `pink`, `lightGray` and `darkGray`, which it does not know, leave the color as it was (#120).
- `migrate --jasper`: a missing or unreadable JasperReports CSV is reported as not compared,
  with the read error (#158).
- `migrate --jasper`: a `.ferro` source that can no longer be read when it is converted for
  JasperReports (it changed after the check) is reported as not compared instead of stopping the
  rest of the folder (#159).
- `migrate --keep`: failures to create output directories or copy PDFs/CSVs warn with their
  destination and error (and in the JSON report's `keepErrors`); only successfully rendered
  outputs are copied. These warnings make `--strict` exit with 1 without counting templates as
  partly supported (#160).
- Dates: a pattern whose only field is `MMM` or `MMMM` (text around it allowed), and `LLL` or
  `LLLL` anywhere, use the standalone month names, as Java does: `sept.` for es_CL and es_CO,
  `Setiembre` and `Set.` for es_PE and es_UY, and `Jan`, `Mär`, `Jun`, `Sep` for German (`Jan.`,
  `März`, `Juni`, `Sept.` before, which `d MMM` and `MMM yyyy` keep) (#138).
- Locales: a tag written with another locale's data takes its own currency sign, as Java 21
  gives it, instead of the other locale's: `¤` is `Kz` for `pt_AO`, `MTn` for `pt_MZ` and a
  zero-width space (U+200B) for `pt_CV` (they were `€`, from pt_PT), `￥` for `ja_JP` and `£` for
  `en_GB` (they were `$`, from en_US), `JPY` for `es_JP` (it was `¤`). A tag without a country,
  or with one that has no currency, takes `¤`: `en` and `ja` wrote `$`, `fr_150` wrote `€`.
  Separators, digits and the locales that have data of their own are unchanged. The signs come
  from the JDK, for every language Java 21.0.13 has and an unknown one, with every two-letter
  and three-digit region: 390,741 tags, each checked against Java (#161).
- Images: WebP, from files, base64 data or `byte[]` fields, in every output format: lossy and
  lossless, with its alpha channel, and the first frame of an animation (drawn where it sits on
  the animation's canvas, the rest left transparent). Pixels are the ones libwebp, the reference
  decoder, gives, in five test files and in the `tree.webp` of JasperReports' `images` sample,
  whose row comes out as JasperReports 7.1.1 draws the same picture saved as PNG. PDF embeds the
  pixels; Excel, Word, PowerPoint, OpenDocument and HTML get a PNG. A broken or hostile file
  gives an error, never a crash, and images larger than 64 million pixels are refused as PNGs
  are. WebP is read with the `image-webp` crate (MIT or Apache-2.0), a new dependency, with
  `byteorder-lite` (Unlicense or MIT) (#173).
- Stretch types follow JasperReports 6.20.6 and 7.1.1 (#165, #114), measured on small
  templates with every stretch type beside stretching texts, in bands and frames, with gaps to
  the bottom, element groups (nested too), floating elements, blank elements that give their
  space back, a band that goes on to the next page and table headers and footers:
  - `ContainerBottom` keeps the distance from the element's bottom to its band's or frame's
    bottom that it was designed with; it went down to the bottom (a rectangle designed 4 points
    above the end of its band ended 4 points too low, 71 points tall instead of 67).
  - `RelativeToTallestObject` and `ElementGroupHeight` grow by what their own element group
    grew (the innermost `<elementGroup>` around them, or else the elements of their band or
    frame together), no longer by what the band grew; `ElementGroupBottom` ends that much below
    where it was designed to end (it was read as `ContainerBottom`). They grow before the band's
    height is known and push down what floats below them. Where a band goes on to the next page,
    a group is still measured against all of its elements as designed. JasperReports' stretch
    sample (StretchReport) draws its outlines beside their own text, no longer all down to the
    bottom of the band: its worst page went from 12.2% to 9.4% off against 7.1.1, every page
    closer than before.
  - A frame stretched by its band or group stretches its children that follow its height or
    bottom (`ContainerHeight`, `RelativeToBandHeight`, `ContainerBottom`) and moves those fixed
    to its bottom; they kept their own height. Subreports, tables, lists and crosstabs inside
    such a frame are not filled a second time, and keep their height.
  - Tables: each row of a table band grows with its own tallest cell, as JasperReports puts the
    cells that end in each row (`rowSpan` counted) in an element group of their own. The
    columns under a column group end level with the columns that span both header rows; they
    ended up to 6 points lower. TaggedPdfA1Report and AccessibleReport, page 2: 4.8% and 4.0%
    off against 7.1.1 before, 0.3% and 0.2% now.

  All 69 fixtures render byte for byte as before. `Element::key` of an element read inside an
  `<elementGroup>`, or with `ElementGroupBottom`, now starts with the new marker
  `model::ELEMENT_GROUP` and the element's group, its own key after it (as table and list
  components with a box carry `model::COMPONENT_BOX`).
- Tables and subreports: the column footers of a table, and the page footer of a subreport, on
  the pages the table or subreport continues past show the values as that page ends, as
  JasperReports fills them: a `Sum` or `Count` is the running total up to the page break (a
  table's footers printed its final total on every page before, 389 where JasperReports prints
  126 and 302). Their `evaluationTime="Page"` values are those of the page break too, and
  `Report`, `Auto` and `Group` ones, which were left empty on those pages, are filled in
  (`Group`: when the group running at the page break ends). The last page, the table footer and
  footers without values print as before. New fixture `70-table-footer-totals`: the same pixels
  as JasperReports 6.20.6 and 7.1.1 (#170).
- `serve`: a request for a template of `--templates` on a server started with `--db` cannot
  send `resources` any more: it is answered `400` (`resources cannot be sent with a template
  that uses --db`), and the template's subreports, style templates and imported parts are read
  from the server's folders only. Such a request also cannot set a parameter, or send rows,
  whose value ends up pasted (`$P!{}`) into any query the template runs, its subreports' and
  datasets' included, or chooses which subreport is loaded (`$P{SUBREPORT_DIR}`), whether
  directly or through a subreport or dataset parameter, a parameters map, a default value, a
  variable or a resource bundle text (`$R{}`); before, only the parameters pasted into the
  template's own query were refused. A parsed template is reused only for requests that read
  it with the same folders and request files. Servers without `--db` answer as before.
- Summary: a table, list or subreport longer than the rest of the page goes on over the next
  pages, as in the detail and the other bands, with `isSummaryNewPage`,
  `isSummaryWithPageHeaderAndFooter` and every `splitType` (#169). Before, a summary that did not
  fit moved whole to a new page and what did not fit there was cut off (the new fixture lost rows
  21 to 30 of its table, its list and its last line: 2 pages instead of 4). A summary with the
  default `splitType` now starts under the last band when its own height fits there (Prevent: on a
  new page) and goes on from there, as JasperReports does. Also in every band: a table, list or
  subreport whose own height does not fit above the page's end moves whole to the next page, even
  when its first rows would fit (JasperReports does not start it there); on a page with nothing
  else on it, it still splits there. Measured in the detail too: such a table no longer prints its
  header and first row at the bottom of the page. Reports whose summary fits where it is printed
  render as before. New fixture `71-summary-table-split`: the same pixels as 6.20.6 and 7.1.1;
  with the summary on a new page, with page header and footer, Prevent, Immediate and a subreport,
  the same pages as both too (`crates/ferroreport/tests/summary.rs`).
- Locales: tags are read without regard to case or separator, as Java reads them: `ES`, `es-es`
  and `DE-ch` format as `es`, `es_ES` and `de_CH` (`de-ch` formatted as `de_DE` and `ES` as
  `en_US` before). Thanks to @abhicodes-007 (#162).
- `migrate --jasper`: a template that loads but is left out of the comparison (JasperReports
  stopped partway through the folder, or a `.ferro` template could not be written as JRXML for
  it) is no longer passed without a word. Each one gets a `not compared with JasperReports: <why>`
  line; the summary adds `N not compared`; the Markdown report says how many and gives why in
  each one's notes; the JSON report adds `notCompared` (the count, `null` without `--jasper`) and
  `jasperNotCompared` per template (why, or `null`). `--strict` and `--strict-pixels` now exit
  with 1 when any template was not compared, and name each one with why. Runs where every
  template is compared print and exit as before.
- Tables and lists: the box of the component element's style is drawn, as JasperReports draws
  it. Its borders go around the part of the table or list on each page (as tall as that part,
  as wide as the element, or as the table's columns when they are wider), over the cells' own
  borders; its background fills that frame in PDF too (Excel already had it); a table's padding
  moves its rows in and adds to its height on every page, a list's moves its contents. In Excel,
  Word and OpenDocument the borders go to the cells on the frame's edges. JasperReports' table
  sample (TableReport, a red border) now renders as 7.1.1 renders it, on both pages; it was
  3.6% off. JasperReports 7 draws the box of a table narrower than its element only as wide as
  the columns; ferroreport draws it as wide as the element, as 6.20.6 does. Tables and lists
  whose style has no borders, padding or background render as before. New fixture
  `69-table-box`: the same pixels as 6.20.6 and 7.1.1, and the same Excel and CSV as 6.20.6.
- Images: TIFF, from files, base64 data or `byte[]` fields, in every output format: its first
  page, in gray, RGB, palette, CMYK or YCbCr, 1 to 16 bits per sample (32 and 64-bit floating
  point too), with its alpha channel; uncompressed, PackBits, LZW, Deflate, JPEG or CCITT
  Group 4 (scanned documents and signatures), in strips or tiles, classic or BigTIFF. They come
  out as JasperReports 7.1.1 draws them, pixel for pixel in 14 test files (JPEG-compressed ones
  within 3 levels): gray of 8 bits or more brightened, as Java reads it as linear light, and CMYK
  turned into RGB as Java does. JasperReports' `images` sample no longer fails on `marbles.tif`,
  whose row comes out the same as JasperReports 6.20.6 and 7.1.1 draw it. PDF embeds the
  pixels; Excel, Word, PowerPoint, OpenDocument and HTML get a PNG. Refused with an error: TIFF
  compressed with old-style JPEG or CCITT Group 3, and tiled TIFF with each color in its own
  plane whose tiles overhang the image. A broken or hostile file gives an error too, never a
  crash, and images larger than 64 million pixels are refused as PNGs are. TIFF is read with the
  `tiff` crate (MIT), a new dependency.
- `ferroreport doctor` reports the images a template names by path (`"logo.bmp"`) that cannot
  be drawn: an unsupported format, or a remote URL. It looks for them next to the template and
  in the folders given with `-r`, as `render` does.
- Examples: runnable Spring Boot and Quarkus invoice services in `examples/integrations/`, each
  serving `/invoices/1` as PDF or Excel through the Java binding, with Maven wrappers for
  Linux, macOS and Windows. CI packages and starts both apps and downloads both formats from each.
  Thanks to @hnln9063.
- Locales: a tag written with another locale's data (`fr_MC` with `fr_FR`'s, `pt_AO` with
  `pt_PT`'s, `de_LU` with `de_DE`'s, an unknown language with `en_US`'s) keeps its own name, as
  in JasperReports. `$P{REPORT_LOCALE}` is `fr_MC` (it was `fr_FR`), so `getCountry()` is `MC`
  and `getDisplayName($P{REPORT_LOCALE})` is `français (Monaco)`; `$R{key}` reads
  `messages_fr_MC.properties`, then `messages_fr`, then `messages` (it read `messages_fr_FR`);
  a tagged PDF's language is `fr-MC`. A `REPORT_LOCALE` given as a parameter now picks the
  resource bundle too, as in JasperReports. Numbers and dates are written as before.
  `getDisplayName`, `getDisplayCountry` and their siblings name every country of a Spanish,
  French, Portuguese, Italian or German locale Java has, in English, Spanish and the locale's
  own language (`Monaco`, `La Réunion`, `Angola`, `Luxemburg`), as Java 21 does; they wrote the
  code (`MC`) before.
- Frames place their children inside their padding, as JasperReports does (#135): a frame's
  elements are moved right and down by its left and top padding, a frame that stretches is as
  tall as its contents plus its top and bottom padding, and a frame split across pages keeps
  that padding on every page (its contents stop above the bottom padding and start again below
  the top padding). Table and crosstab cells, which are printed as frames, do the same. Before,
  a frame's padding moved nothing, so a padded frame's contents were drawn over its padding and
  a padded table cell's text sat in its top left corner. Templates without padded frames or
  cells come out as before (all earlier fixtures render to the same bytes); icon labels were
  already laid out inside their padding and are unchanged. New fixtures `66-frame-padding`,
  `67-frame-padding-split` and `68-cell-padding` render as JasperReports 6.20.6 and 7.1.1 render
  them.

## 1.4.0

Number and date formats for French, Portuguese, Italian, German and every Spanish-speaking
country Java has, matched to Java 21; blank subreports that lose their line, icon labels laid
out as JasperReports 7 lays them out, and meters and thermometers drawn as JFreeChart draws
them; `WEEKNUM` and `WEEKSINYEAR` as JasperReports counts them; `migrate --jasper` comparing
every page's pixels too, with `--strict-pixels`; `--max-rows`; a JSON access log, request IDs
and a render-time histogram for the server; a bank statement example, also a fixture, and every
example rendered in CI. More of JasperReports' own samples come out the same: 77 of the 101 that
can be compared against 7.1.1 (74 in 1.3) and 43 of 88 against 6.20.6 (41 in 1.3). No sample
went from the same to different; the one whose share of differing ink grew is the 6.20.6
chartthemes sample, on its meter page, which JasperReports draws with the sample's chart theme
(ferroreport does not read chart themes). The Rust API keeps 1.3's shape (`cargo semver-checks`
against 1.3.0).

- `ferroreport serve --access-log json` (or `FERROREPORT_ACCESS_LOG=json`) prints one JSON
  object per request for log platforms: time, request ID, method, path, status, milliseconds;
  for a render the template, format, pages, rows, bytes and whether it was streamed; on an error
  the message the client was sent (its first 300 characters). Never the token, the body,
  parameter values or rows, except that an error message can quote the value that could not be
  read. Every response carries `X-Request-Id` (the request's own when it is printable ASCII of
  128 characters or fewer, or a new one). `--access-log` alone prints the same line as before.
  Streamed responses are now logged when the stream ends, so `ms` is the total time.
- Tools: `tools/compat.py` lists what the output changes since a previous release (`--old 1.3.0`,
  downloaded from GitHub Releases and checked against its `SHA256SUMS`, or `--old` a binary):
  every fixture and example rendered by both, page counts, pixels (as `tools/compare.py`) and
  CSV text compared, in `target/compat/report.md` with a diff picture of every page that
  changed; `--strict` fails on any change. Pull requests run it against the latest release, for
  the reviewer, without failing.
- JasperReports' own samples measured again (`docs/samples*.json`, README): 77 of the 101
  comparable 7.1.1 templates come out the same (74 in 1.3.0) and 43 of the 88 6.20.6 ones (41
  in 1.3.0); the subreport MasterReport and iconlabel samples are the same in both, and the
  7.1.1 thermometer sample too, so 21 of the 24 7.1.1 chart samples are.
- Speed: Word, Excel, ODS, ODT, PowerPoint, CSV and tagged PDF exports no longer break each plain
  text into lines twice: the text a cell keeps is cut from the lines laid out for drawing (20,000
  rows of 09-large to DOCX: about 6% less time). Output is byte for byte the same. Measured
  alternately with 1.1.0 on Linux, that export now takes 0.38 s against 1.1.0's 0.39 s, so the
  slowdown seen in 1.3.0 (#78) is gone.
- The French regions whose formats differ from France's in Java 21.0.13 have their own locale:
  `fr_LU` and `fr_MA` group digits with a point (`fr_MA` also has `MAD`, `jui.` for June and
  a.m./p.m.), the CFA franc countries print `F CFA` (fr_SN, fr_CI, fr_BF, fr_BJ, fr_NE, fr_TG,
  fr_ML) or `FCFA` (fr_GA, fr_CG, fr_CF, fr_GQ, fr_CM, fr_TD), fr_NC, fr_PF and fr_WF `FCFP`, and
  fr_BI, fr_CD, fr_GN, fr_HT, fr_KM, fr_MG, fr_MU, fr_RW and fr_SC their own currency;
  fr_DZ, fr_DJ, fr_SY, fr_MR, fr_TN, fr_VU and fr_TD use a 12-hour clock (short date and time,
  `TIME()`), and `DATERANGE("WEEK")` starts on Saturday in fr_DZ, fr_DJ and fr_SY. Before, these
  tags printed fr_FR's. Other `fr_` tags (fr_MC, fr_RE...) still take fr_FR's.
- Every Spanish locale Java 21.0.13 has prints its own numbers and dates: `es` (`¤`, weeks from
  Sunday), es_AR, es_CO, es_CL, es_PE, es_VE, es_UY, es_EC, es_GT, es_CR, es_BO, es_PY, es_SV,
  es_HN, es_NI, es_PA, es_PR, es_CU, es_US, es_BZ, es_BR, es_PH, es_GQ, es_EA and es_IC, with
  their separators (`1.234,50` in Argentina, Colombia, Chile, Uruguay...), currency, month names
  (`setiembre` in Peru and Uruguay), short date and time (`05-07-26, 14:07` in Chile), `TIME()`
  without a pattern (a 12-hour clock in CO, VE, PA, PR, PH and US) and first day of
  `DATERANGE("WEEK")`. `es_419` takes Java's `¤` as its currency sign and starts its weeks on
  Monday, `es_US` is no longer es_MX, and `es` is no longer es_ES in `REPORT_LOCALE`. Spanish
  tags Java does not have (es_XX...) now take `es`'s separators, month and day names, short date
  and time and `TIME()`, as Java writes them, instead of es_419's, and are `es` in
  `REPORT_LOCALE` (they were `es_419`).
- Icon labels place their label and icon where `hAlign` and `vAlign` say (or the
  `hImageAlign` and `vImageAlign` of the element's style), as JasperReports 7 does: side by side
  as one block left, centered or right, each at the top, middle or bottom; one above the other,
  each left, centered or right, as one block up and down. JasperReports' iconlabel sample now
  comes out the same.
- A text narrower than its characters, broken one character a line, no longer ends with an
  empty line: a stretching text field 6 points wide with `Ab` is two lines tall, as in
  JasperReports, not three.
- Icon labels are sized as JasperReports 7 sizes them: the icon as wide as its text, half its
  font size from the label, which gets the rest of the width, or shrinks to its text unless
  `labelFill` is `Horizontal` or `Both`; with `Vertical` or `Both` it is as tall as the element.
  Both go inside the component's padding (its own `<box>` is read), the icon above or below the
  label when it does not fit beside it, and the element is printed as tall as its content asks.
  Before, the icon had a square as tall as the element and the label the rest.
- tools/samples.py gives ferroreport the font extensions inside the JasperReports jars as resource
  folders, as JasperReports finds them on its class path. The iconlabel sample draws its icons in
  "JasperReports Icons", the icon font of JasperReports' core jar (not of the sample), which
  ferroreport does not have built in; it was drawn without them.
- A limit on the rows one render reads (#108): `Renderer::max_rows`, `--max-rows` for `render`
  and `serve` (answered `413` and counted in `ferroreport_render_limited_total`), `max_rows=` in
  Python, `maxRows` in JavaScript and `.maxRows(n)` in Java. The rows of subreports, tables,
  lists, charts and crosstabs count toward the same total, so a report that reads many rows but
  prints few pages (only a summary, one chart over all the rows) stops at the first row past the
  limit instead of running until the timeout. `Limits` is unchanged.
- Thermometer charts are drawn as JasperReports 7 draws them (JFreeChart's `ThermometerPlot`):
  the bulb and stem at their fixed size with both outlines, the mercury and its rounded top,
  the range marks where each range starts in green, orange and red, the axis with whole-number
  ticks, and the value in the bulb or beside the stem. JRXML 7 ranges (`<lowRange>` without a
  `<dataRange>`) are read, and a thermometer without `mercuryColor` takes its range's color.
- Benchmarks measured again with 1.3, against JasperReports 6.20.6 and 7.1.1 (README, website,
  `docs/benchmarks*.json`). The machine was slower in this run (JasperReports itself took 10 to
  30% longer), so the times are higher than 1.1.0's. Built on the same machine and run
  alternately, 1.3.0 is within a few percent of 1.1.0 (8% at most), except Word (DOCX) export of
  20,000 rows, about 17% slower, and ODS and ODT of 100,000 rows, slower by design since 1.2 in
  exchange for a fraction of the memory (67 and 40 MiB instead of 248 and 264). The peak memory
  of the same binary moves by a few MiB with the state of the page cache (the invoice: 15 MiB in
  that comparison, 18 MiB in the published run).
- The race GIF at the top of the README shows 1.3's numbers, as the website's race does:
  JasperReports 2.90 s for one invoice from a cold start, ferroreport 268 in the same time
  (was 2.63 s and 234). The promo video still shows 1.1's.
- Build: simplify two boolean expressions, in DataMatrix encoding and JRXML element parsing, that
  Clippy on Rust 1.96 reports. Rendering is unchanged.
- A subreport or table whose report prints nothing (no rows, `whenNoDataType="NoPages"`)
  is blank even when its report has a page footer, so `removeLineWhenBlank` removes its line
  as in JasperReports. Its page footer used to count as content. JasperReports'
  subreport/MasterReport sample now lays its cities out 30 points apart, as JasperReports does.
- Icon labels written in the JasperReports 7 form, with `<labelTextField>` and
  `<iconTextField>` straight inside the component, are drawn. They were left out, so the
  component printed nothing.
- French number and date formats, as Java 21 has them: `fr`, `fr_FR`, `fr_BE`, `fr_CA` and
  `fr_CH` (for the other `fr_` tags, see the French regions entry above), with their separators
  (a narrow no-break space between groups, a no-break space in Canada), currency, month and day
  names, AM/PM and short date and time. A currency pattern in French Switzerland takes a point as
  its decimal separator, as Java does. Before, these locales printed `en_US`'s.
- Website: the home page is also in Portuguese (Brazil), at `/pt/`, with PT in the EN / ES
  switch of the home pages and in their `hreflang` alternates and the sitemap; its other links
  go to the English documentation, migration guide and comparison.
- Meter charts are drawn as JasperReports 7 draws them (JFreeChart's `MeterPlot`): the dial
  sized for a half circle, its background past the intervals, translucent intervals over the
  ticks, labels only where intervals end, the value with its units under the center, the
  needle only for a value in range, and JFreeChart's colors and fonts where the template sets
  none. The `shape` (pie, chord, circle) and a JRXML 7 `<tickLabelFont>` are read.
- `migrate --jasper` also compares every page's pixels when `pdftoppm` (poppler) is on the PATH,
  with the threshold and measure of `tools/compare.py`, and gives the worst page's share of
  differing ink in its summary and `--report` (JSON: `pixels`, and `worstPage`, `worstPageDiff`,
  `pagesDiffering` for each template); `--keep` also writes the diff picture of each page that
  differs. Without `pdftoppm` the check is skipped, with a note. Whether a template is the
  same (`same` in the JSON, and what `--strict` fails on) still means the same pages, texts and
  numbers, as in 1.3: the pictures are reported beside it.
- Docs: rows from pandas, Polars and SQLAlchemy in Python (README and the Data section of the
  documentation, in English and Spanish).
- Tests: every template in `examples/` (the `.ferro` files and each folder's report) is
  rendered on every push, so an example that stops rendering fails CI.
- Functions: `WEEKNUM` counts aligned weeks (days 1-7 of the year are week 1) and
  `WEEKSINYEAR` gives 53 only when the year starts on a Thursday, or a Wednesday in a leap year,
  as JasperReports' functions do, whatever the locale. Before, both followed the locale's weeks
  (`WEEKNUM(DATE(2026,1,4))` was 2, `WEEKSINYEAR` of 2025 was 53). In French, `TIME()` without a
  pattern prints `10:30:15 UTC` (`10 h 30 min 15 s UTC` in Canada), and `DATERANGE("WEEK")`
  starts on Monday in France, Belgium and Switzerland.
- Spanish locales print what Java 21.0.13 prints: AM/PM with a no-break space (`p. m.`), the
  short date and time of a date without a pattern for es_DO (`5/7/26, 2:07 p. m.`) and es_MX
  (`05/07/26, 14:07`), and `TIME()` without a pattern for es_DO (`10:30:15 a. m. UTC`) and
  es_MX (`10:30:15 UTC`).
- Portuguese number and date formats, as Java 21 has them: `pt`, `pt_BR` and `pt_PT` (other `pt_`
  tags take pt_PT's), with their separators (a no-break space between groups in Portugal),
  currency, month and day names, AM/PM ("da manhã" / "da tarde" in Portugal), short date and
  time and `TIME()` without a pattern. Before, these locales printed `en_US`'s.
- Italian number and date formats, as Java 21 has them: `it`, `it_IT` and `it_CH` (other `it_`
  tags take it_IT's), with their separators (in Switzerland a point for decimals and `’` between
  groups), currency, month and day names, short date and time, `TIME()` without a pattern, and
  weeks starting on Monday in `DATERANGE("WEEK")` for Italy and Switzerland. Before, these
  locales printed `en_US`'s.
- German number and date formats, as Java 21 has them: `de`, `de_DE`, `de_AT` and `de_CH`
  (`de_LI` takes de_CH's, other `de_` tags de_DE's), with their separators (in Austria a
  no-break space between groups and a point in amounts with a currency, in Switzerland a point
  for decimals and `’` between groups), currency, month and day names (Austria's "Jänner"),
  short date and time, `TIME()` without a pattern, and weeks starting on Monday in
  `DATERANGE("WEEK")`. Before, these locales printed `en_US`'s.
- `migrate --jasper` starts JasperReports in UTC, as its time zone parameter and ferroreport's
  defaults already are. On a machine in another zone, expressions that use the Java runtime's
  own zone (`new SimpleDateFormat(...)`, `HOUR`, `DATEFORMAT`) came out shifted in
  JasperReports only and were reported as differences.
- Examples: a bank account statement (`examples/bank-statement/`), with a running balance,
  debit and credit columns, monthly groups with totals and a closing summary. It renders the
  same as in JasperReports 7.1.1.
- `migrate --strict-pixels` (with `--jasper`) fails when a page of a template both engines
  render is a different picture (over 0.15% of its ink), listing each template with its worst
  page, or when the pages could not be compared (no `pdftoppm`). `--strict` and `same` do not
  change.
- Server: `/metrics` adds `ferroreport_render_duration_seconds`, a histogram of render time
  with a `format` label (buckets from 5 ms to 60 s), for percentiles and alerts, and
  `ferroreport_build_info{version="..."}`. Every existing metric keeps its name and meaning.
- Tests: the bank statement example is also a fixture (`fixtures/65-bank-statement`, in JRXML 6),
  so CI keeps its page count and `tools/compare.py` compares it with JasperReports 6.20.6, which
  renders it the same, pixel for pixel.

## 1.3.0

Paragraph indents and tab stops, JasperReports font extensions, simulated bold and italic, a
migration guide and a comparison page, the website and documentation in Spanish, and more of
JasperReports' own samples coming out the same: 74 of the 101 that can be compared against
7.1.1 (73 in 1.2) and 41 of 88 against 6.20.6 (34 in 1.2). No sample came out worse than in
1.2, and the Rust API keeps 1.2's shape (`cargo semver-checks` against 1.2.0).

- Website: a guide to migrating from JasperReports (`migrate.html`, in English and Spanish):
  checking a folder with `ferroreport migrate --jasper`, what to do with scriptlets, Java
  classes and `.jasper` files, `JasperFillManager` replaced with the Java library, data
  sources, exports, both engines side by side, and an FAQ. A comparison with JasperReports,
  OpenPDF, OpenHTMLtoPDF with Thymeleaf, iText 8, Typst, Carbone, Apache POI and FastExcel
  (`compare.html`, both languages), with its sources and where ferroreport is weaker. Both are
  in the menu, the sitemap and the documentation's contents. And `llms.txt` at the site's root:
  what ferroreport reads and writes, where rows come from, what it does not do, install lines
  and the README's numbers, in plain text for assistants and search tools.
- Website and READMEs: Java installs from Maven Central
  (`io.github.cristianencarnacion:ferroreport`), not JitPack, and the Java, JavaScript and
  Python READMEs list every output format.
- Package descriptions on crates.io, npm, PyPI and Maven Central name every output format
  (PDF, XLSX, DOCX, PPTX, ODS, ODT, CSV, HTML) and say that JasperReports JRXML is read without a
  JVM; npm and PyPI have "JasperReports alternative" among their keywords, and PyPI's
  classifiers say the package is stable. The VS Code extension's description lists every
  format too. They change on the registries with the next release.
- README: the compatibility table no longer lists subdataset queries as missing (tables, lists,
  crosstabs and charts that pass `$P{REPORT_CONNECTION}` have run their SQL query since 1.0),
  and the database section says which callers take a database and which take rows. The status
  line names the latest release instead of "version 1.0".
- Crosstabs: the built-in variables `ROW_COUNT`, `COLUMN_COUNT`, `IS_EVEN_ROW` and
  `IS_EVEN_COLUMN` work in cells, headers and their styles, with JasperReports' values (detail
  rows and columns counted from 1, totals not counted, null where JasperReports leaves them
  null). JasperReports' `book` and `crosstabs` samples (`OrdersReport`) use them for striped rows.
- Expressions: `new ArrayList()`, `new LinkedList()` and `new Vector()` (empty, with an initial
  capacity, or a copy of a list), as in a variable's initial value. JasperReports'
  `nopagebreak` sample (`NoPageBreakReport`) now renders the same as JasperReports 7.1.1.
- Expressions: what Java would throw as a `NullPointerException` (a method called on null, null
  in arithmetic, in a comparison or as a condition) makes the whole expression null instead of
  stopping the render, as JasperReports does by default (`net.sf.jasperreports.evaluator.ignore.npe`).
  A print-when expression, a conditional style or an increment-when that gives null counts as
  false. `fixtures/59-null-pointer` matches JasperReports 6.20.6 pixel for pixel; JasperReports'
  `xlsfeatures` samples (`XlsFeaturesReport`, `MacroReport`) now render the same as
  JasperReports 7.1.1. Templates that set `ignore.npe` to false get a warning: that setting is
  not supported.
- Text fields with `evaluationTime="Master"` and the variables `MASTER_CURRENT_PAGE` and
  `MASTER_TOTAL_PAGES`: resolved when the report ends, with the number of the page the field is
  on and the number of pages; the two variables are null anywhere else, as in JasperReports. In
  a subreport they stay null (its pages are not the master's). JasperReports'
  `tableofcontents` sample (`TablePart`) now renders the same as JasperReports 7.1.1.
- Expressions: the `java.util.Locale` methods `getDisplayName`, `getDisplayLanguage`,
  `getDisplayCountry`, `getLanguage` and `getCountry` on `$P{REPORT_LOCALE}` (or any locale tag
  such as `"es_DO"`), with Java 21's names: in English, in Spanish, and for about 70 common
  locales in their own language (`Deutsch (Deutschland)`); other languages give English names.
  JasperReports' `i18n` sample (`I18nReport`) now renders; it differs from JasperReports 7.1.1
  only in a date with the pattern `full,short`.
- Expressions: a static field of one of the template's own classes, a class a parameter, field
  or variable is declared with (`<parameter name="greeting" class="Greeting"/>`), is read as an
  enum constant: `Greeting.bye` is the text `"bye"`, which is how an enum comes in JSON, so
  `$P{greeting} == Greeting.bye` holds when the parameter is `"bye"`. JasperReports' `java1.5`
  sample (`Java5Report`) now renders the same as JasperReports 7.1.1.
- Layout: `isRemoveLineWhenBlank` decides whether a blank element's space goes once the
  elements above it have stretched and floated, as JasperReports does, rather than from the
  design: a blank "space remover" under stretching text now gives its space back, and one that
  a stretched neighbour reaches keeps it. An element with `isPrintWhenDetailOverflows` that
  continues on the next page (a frame or text split by the page break) is no longer also
  printed again in full there, and a band that continues with such elements keeps its top, as
  in JasperReports. JasperReports' `stretch` sample (`StretchReport`) now has 14 pages, as in
  JasperReports 7.1.1, instead of 21; a template of that kind could also run without end.
- Fonts: JasperReports font extensions are read from resource folders, where JasperReports
  finds them on its class path. `render` and `check` look for a `jasperreports_extension.properties`
  at the root of the template's folder and of each `-r` folder, and register the families
  (`normal`, `bold`, `italic`, `boldItalic`) and font sets of the `fonts.xml` files it names, with
  their font files; what cannot be read is a warning. In Rust, `Renderer::load_font_extensions`
  does the same for the renderer's resources. JasperReports' `unicode` sample, which brings its
  own Noto and Arphic fonts this way, now has its Indic scripts, Tibetan, Khmer and Chinese.
- Text in a font with a line gap (leading; DejaVu has none) starts lower, as in
  JasperReports: its first baseline is the gap and the ascent below the top of the text, not
  the ascent alone. The lines after it keep their spacing.
- Text: paragraph indents and tab stops (`<paragraph firstLineIndent leftIndent rightIndent
  tabStopWidth>` and its `<tabStop>`s, in a style or on the element) are laid out as
  JasperReports lays them out: each line in segments, each tab moving to the next stop (the
  custom left, center and right stops, then the default ones every `tabStopWidth` points, 40
  unless set), a segment that does not fit moving to the next line at the first stop, the
  first line of each paragraph at its indent, and right-aligned and centered lines aligned as
  a whole by their last segment; justified lines are spread over the room they had. They
  used to be ignored, and tabs drawn as spaces. A text
  with tabs and no paragraph settings now has the default stops too. JasperReports'
  `paragraphs` sample now comes out the same. In 1.x the settings are kept in a hidden
  report parameter, `ferroreport.text.paragraphs` (`text::PARAGRAPHS`), which `inspect` and
  the server do not list.
- Fonts: bold and italic text in a registered family that has no bold or italic face is
  drawn, as in JasperReports, from the family's regular face with the style simulated in PDF
  output: bold as outlines stroked as well (a thirtieth of the size wide), italic slanted by
  iText's angle. It used to be drawn plain.
- A summary with `splitType="Immediate"` that does not fit the rest of the page starts there,
  as in JasperReports, when its first element fits, and goes on over the next pages (with the
  page header and footer only with `isSummaryWithPageHeaderAndFooter`); it used to move whole
  to a new page. Where a band splits, a text whose own height does not fit above the page's
  end moves whole to the next page instead of leaving its first lines behind, and a blank
  element with `isRemoveLineWhenBlank` still removes its line where the band continues.
- Website: code blocks are in color, by language (shell, JSON, JavaScript, Python, Java, C#, PHP,
  Rust, XML and `.ferro`), with a small script of the site's own (`site/highlight.js`) and
  colors that keep WCAG AA contrast. Comments in the playground's editor are easier to read too.
- Website: the home page and the documentation are also in Spanish, at `/es/` and
  `/es/docs.html`, with an EN / ES switch in the menu of every page and the same section anchors
  in both languages.
- JasperReports' own samples measured again with `tools/samples.py` (`docs/samples.md`,
  `docs/samples-7.1.1.md`): against JasperReports 7.1.1, 74 of the 101 templates that can be
  compared come out the same (73 before), 19 differ and 8 are not rendered (the 8 that call
  Java classes shipped with their sample); against 6.20.6, 41 of 88 are the same (34 before),
  41 differ and 6 are not rendered (15 before). `tools/samples.py --tag 7.1.1` fetches the
  samples from the repository's top-level `demo/` folder, where JasperReports 7 keeps them, and
  takes a relative `--samples` folder.
- ODS: per-mille patterns such as `#,##0.0‰` stay formatted text, as in JasperReports, even
  when cell type detection is enabled. This preserves `12.3‰` for `0.0123` in LibreOffice,
  which ignores the numeric display factor needed to scale it. A quoted `‰` stays literal
  and does not prevent a cell from being numeric.
- ODS: with `--xlsx-numbers` (`XlsxOptions::detect_cell_type`), a text whose pattern is all
  digits (`dd/MM/yyyy`, `yyyy-MM-dd HH:mm:ss`, `H:mm`) is written as a date or time cell, so
  Calc can sort and filter it, with a style made from the pattern. The cell holds what the
  text shows: a pattern without a time gives the date at midnight. Patterns with month or day
  names, AM/PM, two-digit years, 12-hour clocks or milliseconds keep the formatted text, as
  does every date without the option.

## 1.2.0

PowerPoint export, charts drawn as JasperReports 7 draws them, large OpenDocument files in the
memory of a small one, fonts that fall back for missing characters, hyphenation, a designer for
people who do not program, and text shaped with harfrust. Every 1.1 template renders as before
and the Rust API keeps 1.1's shape (`cargo semver-checks` against 1.1.0).

### Fixes

- `FaceData` and `FontSet` are again `UnwindSafe` and `RefUnwindSafe`, as in 1.1.0 (the move to
  harfrust had dropped both).
- README: the PyPI package is listed as available, and the two Contributing sections are one.
- Benchmarks: ferroreport's ODS and ODT at 100,000 rows measured again now that they are written
  as they are made: 68 MiB and 38 MiB (were 246 and 264), in 5.3 s and 4.4 s (were 3.5 and 2.5;
  `docs/benchmarks-odf-streaming.json`).

### OpenDocument: large reports in the memory of a small one

- ODS and ODT no longer keep the document's body in memory until it is written. Their styles
  come before the body in the file, so a large report is now filled once more first to find
  them, and its rows are then compressed and written as they are made, like a large XLSX
  workbook. A spreadsheet is filled three times (its columns, its styles, its rows), a text
  twice; reports under about 100,000 elements are still filled once. Peak memory of
  `ferroreport render` for `fixtures/09-large`: 100,000 rows as ODS 68 MiB (was 253 MiB), as
  ODT 37 MiB (was 265 MiB); a million rows as ODT 37 MiB (was 1,672 MiB).
- This needs rows that can be read again, as for XLSX: a data file, the rows the command line
  and the server put aside (now also for `.odt` from standard input or sent one per line),
  Python, and `Renderer::render_rows_to` in Rust, which now also reads them twice for ODT.
  `Renderer::render_to`, `OdsStream::new` and `OdtStream::new` keep the body in memory as
  before.
- Small documents are the same bytes as in 1.1.0. A large one has the same files inside; only
  `content.xml` is stored with its sizes after it, as the XLSX sheet already is.
- If the rows read the second time are not the ones read the first (a table that changed
  between the queries) and need styles the first pass did not see, those styles go to
  `styles.xml`, so the file still opens; LibreOffice then shows their rows at its default
  height.

### PowerPoint: PPTX

- `-o report.pptx` or `--format pptx` on the command line, `"format": "pptx"` in the HTTP API
  (answered as `application/vnd.openxmlformats-officedocument.presentationml.presentation`),
  `Format::Pptx` in Rust, `format="pptx"` in Python, `{ format: "pptx" }` in JavaScript,
  `Format.PPTX` in Java, and "Report as PowerPoint" in the designer's Save menu.
- Laid out like JasperReports' PPTX exporter: each page is a slide of the report's page size
  and each element a shape where it is on the page. Texts are text boxes with their fonts,
  sizes, bold, italic, underline, strike-through, colors, highlight, superscript and
  subscript, alignment, padding, background, line spacing and rotation; rectangles (rounded
  too), ellipses and lines are shapes with their fill and pen; frames are rectangles under
  their elements; images are pictures (each stored once) cut to their element as in the PDF;
  charts and barcodes are drawn as pictures.
- Where Jasper's exporter leaves things out: borders that differ by side are drawn as lines,
  and links to a page or an anchor of the report jump to its slide (links to web pages and
  other files work in both).
- Slides and pictures are written as the pages are filled, so a long report does not stay in
  memory. A report without pages is a presentation without slides.
- The `.pptx` of 54 of the 55 fixtures opens in LibreOffice Impress with a slide for each page
  of its PDF; 09-large (477 slides) needs more memory than the machine it was checked on had,
  and was checked from its first 2,000 rows. Against the `.pptx` JasperReports writes for 53
  fixtures: the same slides, and all but one of 88,506 text boxes at the same place and size
  with the same font size.
- Not yet: `net.sf.jasperreports.export.pptx.*` properties and embedded fonts.
- For contributors: `tools/oracle` writes JasperReports' own `.pptx` (`out.pptx`).

### Benchmarks of 1.1.0

- Every published number is measured again with 1.1.0, against JasperReports 6.20.6 and 7.1.1
  on the same 2-CPU machine (`docs/benchmarks.json`, `docs/benchmarks-7.1.1.json`,
  `docs/benchmarks-concurrent.json`, the README, the site). Some got worse and say so: an
  invoice from a cold start is now about 200× faster than JasperReports, not 250× (JasperReports
  starts faster on this machine than in the 0.12 runs), against a warm JVM 3 to 5× faster, not
  3 to 6×, and a million rows take 16 MB of memory, not 13 MB (the engine itself is larger), in 12 s
  instead of 14 s.
- `tools/bench_all.py` also measures a right-to-left report (`52-arabic`), the 20,000-row report
  to each format (PDF, XLSX, DOCX, ODS, ODT, CSV) for both engines, and 100,000 rows to XLSX, ODS
  and ODT, so the cost of each output is published: ODS and ODT keep the document in memory and
  take the most (about 250 MiB for 100,000 rows).
- `--wait-idle` in `tools/bench_all.py` and `tools/bench_concurrent.py`, for a machine that other
  work shares: each run starts on an idle machine, and a run that other processes took CPU time
  from is done again (`tools/idle.py`). The results record the CPU, the memory, the kernel, the
  JVM flags from the environment and how busy the machine was.
- `tools/http_check.py` again (`docs/http-check.json`): a million rows over HTTP now peak at
  47 to 49 MiB in the server, so the docs say about 50 MB instead of 45 MB.
- The race on the website, its GIF and the promo video use the new invoice timings (2.63 s
  against 11 ms: 234 invoices in the time JasperReports takes for one, not 301), and the
  playground's JasperReports times are measured again.

### Text shaping with harfrust

- Right-to-left and complex text (Arabic, Hebrew, Devanagari, Thai...) is shaped with harfrust
  0.16, the HarfBuzz project's maintained Rust port, instead of rustybuzz, which is no longer
  maintained (RUSTSEC-2026-0206). Output is unchanged: every fixture renders to the same bytes
  in every format, and the text `pdftotext` extracts is the same. Each font's shaping tables
  are still read once and kept with the font, and shape plans are still made once per
  direction and script.
- Speed: shaping takes fewer instructions (2,000 rows of the Arabic fixture: 11% fewer, of the
  Devanagari one: 18% fewer, of the Thai one: 2% more). harfrust reads a font's old-style
  `kern` table the first time it shapes with it, even with kerning off: for FreeSerif (the
  Thai and Devanagari fixtures) that is about 10 million instructions, a few milliseconds,
  once per process. Latin text is not shaped and takes the same time as before (09-large).
- Dependencies: harfrust (MIT), with read-fonts and font-types (MIT or Apache-2.0), replaces
  rustybuzz and self_cell. resvg still uses rustybuzz to lay out text in SVG images, so it stays
  in the build; `deny.toml` no longer needs to ignore its advisory.

### Font fallback and hyphenation

- Hyphenation of long words at line ends, when the template asks for it with ferroreport's own
  report property `ferroreport.text.hyphenate` (JasperReports does not hyphenate, and ignores
  it): `true` hyphenates every plain text of the report in the language of the render's locale,
  `es`, `en_US`... in that language, `false` not at all. Tables, lists and subreports without a
  setting of their own follow the report they are in. The property is also a parameter of the
  same name, so a render can set it (`-p params.json`, the packages, the HTTP API) without
  touching the template. On an element it is not read (a warning says so). A word that does not
  fit is cut after the last syllable that fits with a hyphen, which is drawn. Plain text only;
  the height of stretching texts and page splits follow the hyphenated lines. Patterns for
  English, Spanish, French, Italian, Portuguese and Catalan are built in (hypher, MIT or
  Apache-2.0, no dependencies; the command line grows by about 60 KB); the Cargo feature
  `hyphenation-all` builds in all 48 languages of hypher, and `default-features = false`
  leaves hyphenation out. Templates without the property render as before.
- PDF: a character the text's font does not have is left out, as JasperReports leaves it out,
  instead of being drawn as the font's missing-glyph box. It takes no width when the lines are
  drawn and aligned, and still counts as wide as that box for the text's height and where it is
  cut, as in JasperReports (checked against 6.20.6, identical pages). Text shaped with
  harfrust (right to left, complex scripts) still shows the box.
- Font sets, as the `<fontSet>` of a JasperReports font extension defines them:
  `--font-set "Serif Fallback=DejaVu Serif,DejaVu Sans"` (or `Renderer::register_font_set`)
  makes a text whose font name is `Serif Fallback` draw the characters DejaVu Serif lacks in
  DejaVu Sans. The text is cut into runs as JasperReports cuts it: the longest run one family
  has, in the first family that has all of it; a character no family has stays in the first
  family. Measured, broken into lines and embedded in the PDF with the font of each run;
  checked against JasperReports 6.20.6 with a font extension that defines the same sets
  (fixture 56-font-fallback, identical PDF, XLSX and CSV).
- `--font-fallback` (`Renderer::font_fallback`) does the same for every font, without a font
  set: characters a text's font lacks are drawn in the first of the `--font` families (in the
  order given), DejaVu Sans, DejaVu Serif and DejaVu Sans Mono that has them. Off by default,
  as JasperReports does not do it; texts whose characters are all in their font are drawn as
  before either way.

### Designer

- The designer is easier for people who do not program: text and fields are written as
  `Invoice {number} · {customer}` (type `{` to choose a field) and fields show on the page as
  pills, formulas stay under Advanced untouched; the bands have plain names ("Each row of your
  data") and empty ones are slim strips to drop on; the page fills the width, with the PDF in a
  Preview tab and Download PDF (or Excel, Word, PowerPoint) as the main button; the properties are in
  sections; problems are said in plain words, with the engine's message under "Technical
  details"; a three-step guide on the first visit; English and Spanish. Its browser tests run
  in CI.

### Charts as JasperReports 7 draws them

Charts follow JFreeChart 1.5's layout rules as JasperReports 7.1 uses them, measured against
the charts of JasperReports' own samples, instead of an approximation of its look.
Of JasperReports 7.1.1's 24 chart samples, 20 now come out pixel for pixel the same (none did
before), which takes the 7.1.1 samples that match from 47 to 67 of 101. Still different: the
bar chart sample with a chart customizer, meter and thermometer charts, and one page of the
time period bar chart. JasperReports 6.20 draws charts with JFreeChart 1.0.19 (framed legend,
3D charts in 3D), so its chart samples still differ.

- Bar, stacked bar, line, area and stacked area charts (and their 3D variants, which
  JasperReports 7 draws flat) come out the same as JasperReports draws them: plot insets, the
  room the axes take, tick units and tick labels, category labels shortened with `...` the way
  JFreeChart shortens them, legend items and spacing (no frame around the legend), series
  colors, shapes and grid lines.
- Pie charts come out the same as JasperReports draws them: the pie's size and place, its
  shadow, section outlines, the labels' boxes, shadows and link lines, and how labels are
  moved apart when they would overlap. 3D pie charts are drawn flat with their
  `foregroundAlpha`, as JasperReports 7 draws them.
- XY line, XY area, scatter, time series, XY bar, bubble, candlestick and high-low charts come
  out the same as JasperReports draws them: number and date axes (JFreeChart's date tick
  units, from milliseconds to years, and their formats), the room the range axis takes
  decided before the domain axis's, series drawn last to first, shapes, bars, bubbles sized on
  the range axis, candlestick bodies, wicks and volume bars. High-low charts draw open and
  close ticks only when `isShowOpenTicks` and `isShowCloseTicks` ask for them, as in
  JasperReports.
- Gantt charts come out the same as JasperReports draws them: tasks down the left, the date
  axis on top with JFreeChart's date ticks, bars placed as BarRenderer places them, and the
  done and not-done parts of each task or subtask as a band through its middle.
- Multiple axis charts made of bar and line charts come out the same as JasperReports draws
  them: every chart's value axis beside the plot in the order given, each in its own color and
  format, the grid lines of the first one, the last chart drawn first, and shapes handed out
  chart after chart.
- Where a chart drawn as SVG is translucent (3D pie sections with a `foregroundAlpha` below 1,
  candlestick volume bars), the PDF gets the same opaque bitmaps JasperReports writes there,
  pixel for pixel, instead of translucent vector shapes.
- Text in charts is measured as JFreeChart measures it (AWT's whole-point font metrics) and
  written as glyph outlines, as JasperReports writes it: chart text is no longer selectable
  in the PDF.
- `net.sf.jasperreports.chart.render.type=svg` (on the chart, in the report's properties or
  in a `jasperreports.properties` among the resource folders) measures text the way
  JasperReports does when it draws charts as SVG.
- What a chart draws inside its plot is clipped to the plot, as in JasperReports.
- The value axis of horizontal bar charts is above the plot, and a series color given alone
  replaces only the first default color, as in JasperReports.
- `tools/samples.py` runs JasperReports in the UTC time zone, like the rows' dates, so samples
  that read a date's month or day (the time series ones) group their rows the same on any
  machine.

## 1.1.0

### Short forms in `.ferro`

For people who do not come from JasperReports. Each one compiles to the same JRXML as its long
form, the long forms keep working, and every 1.0 template compiles as it did (checked against
the JRXML 1.0.2 made of the examples, the documentation and every fixture).

- `text` is one part for both kinds of text: `text : Overdue` is a static text, and
  `text : Invoice {number} · {customer}` is a text field that prints
  `"Invoice " + $F{number} + " · " + $F{customer}`. `{total}` alone is the value itself, so
  `pattern=` formats it, and a text that starts with `=` is an expression
  (`text : ={qty} * {price}`). `\{`, `\}`, `\$`, `\=` and `\\` print the character itself.
- `{name}` means `$F{name}` in any expression (`if : {overdue}`, `each : {lines}`,
  `variable total Double calculation=Sum : {amount}`). Strings, comments and the places where
  Java writes a brace are left alone, and so is every brace in a report with
  `language=groovy` or `javascript`.
- Fields written as `{name}` need no `field` line: they are declared where they are used (the
  report, or the `each` they are in) with class `Object`, so their values keep the type the
  data gives them. Declare a field to give it a class, such as `Date` for dates.
- Attributes with plain names, on parts and styles: `color=` (forecolor), `background=`
  (backcolor, and `mode=Opaque` so it shows), `align=left|center|right|justify` and
  `valign=top|middle|bottom` (text alignment, or image alignment on an image), and `size=`
  (font size). Colors may be named as JasperReports names them (`red`, `gray`, `orange`...)
  or written in hex. When a line also gives the JRXML name, the JRXML name is used.
- `size=` on a text or a style is now written to JRXML as `fontSize=`. ferroreport always read
  it as the font size, so nothing it renders changes; JasperReports now reads it too.
- `ferroreport convert` still writes the long forms.
- `examples/invoices-short.ferro` is `examples/invoices.ferro` in the short forms, and prints
  the same PDF.
- VS Code extension: highlighting for `text`, `{name}`, escapes, color names and alignments,
  and snippets for `text`, `text=` (an expression) and `field`; the other snippets use the
  short forms.

### OpenDocument: ODS and ODT

- New output formats: OpenDocument spreadsheet (`.ods`) and text (`.odt`), for LibreOffice and
  other OpenDocument applications. Pick them with the extension of `-o`, `--format ods|odt`,
  `"format": "ods"` in the HTTP API, `Format::Ods` / `Format::Odt` in Rust, `format="ods"` in
  Python, `{ format: "odt" }` in JavaScript and `Format.ODS` / `Format.ODT` in Java.
- ODS is laid out like the XLSX export (and JasperReports' ODS exporter): every page on one
  sheet, cells cut at element edges, merged cells, fonts, colors, borders, padding, alignment,
  rotation, column widths and row heights, images over their cells, charts and barcodes as
  pictures, anchors as named ranges. `--xlsx-numbers` (`XlsxOptions::detect_cell_type`) now
  also writes ODS numbers as numbers, with a number style made from their Java pattern.
- ODT is laid out like the DOCX export (and JasperReports' ODT exporter): a table per page,
  a page break between pages, texts with their fonts and styled runs, cell borders and
  backgrounds, pictures, links and bookmarks. Ellipses and slanted lines are drawn as
  pictures.
- Both are valid packages (`mimetype` stored first, manifest, `content.xml`, `styles.xml`) with
  the report's page size. The 50 fixtures not filled from a database open in LibreOffice
  with as many pages as their PDF.
- Not yet: `net.sf.jasperreports.export.ods.*` / `.odt.*` properties, dates as date cells,
  per-mille number styles, upside-down text in ODT. Both formats keep the document's body in
  memory until it is written.
- `tools/oracle` can also write JasperReports' own `.ods` and `.odt`, for comparison.

### A visual designer

- **A visual designer in the browser**, the first version: <https://cristianencarnacion.github.io/ferroreport/designer/>.
  Paste or upload a sample of your data (JSON) and its fields are listed with their types; drag
  them onto the report's bands, or add text, lines, rectangles, ellipses, images, the page
  number and today's date. Select, move and resize with the mouse or the keyboard, on a grid;
  change text, font, colors, alignment, borders and number or date format in a properties
  panel; undo and redo. The PDF is made again beside the page as you edit, by the WebAssembly
  engine, so nothing is uploaded. It opens `.ferro` and `.jrxml`, saves both, and downloads the
  report as PDF, Excel or Word. Parts it cannot edit yet (charts, tables, crosstabs, subreports,
  barcodes) are shown and kept as they are.
- JavaScript: `toTree(template, options?)` gives any template (JRXML 6 or 7, or `.ferro`, with
  the files it imports in `options.resources`) as a tree of its JRXML 7 form, and
  `fromTree(tree, "jrxml" | "ferro")` writes one back. Rust: `ferroreport::design::to_tree` and
  `from_tree`.
- The website is assembled by `tools/assemble-site.sh`, for the Pages workflow and to try it
  locally; `bindings/wasm/build.sh` honours `CARGO_TARGET_DIR`.

### Right-to-left and complex scripts

- Arabic and Hebrew run right to left. Lines are ordered with the Unicode Bidirectional
  Algorithm, so numbers, Latin words and parentheses inside them stay in reading order, and
  Arabic letters join. A text whose paragraph starts with a right-to-left letter runs right to
  left as a whole, as JasperReports decides it; Left, Right and Center stay where they are, and
  the last line of a justified paragraph sits on the right. The two new fixtures (52-arabic,
  53-hebrew-mixed, styled text included) match JasperReports 6.20.6 pixel for pixel, with the
  same XLSX and CSV.
- Devanagari, Thai and the other complex scripts are shaped with rustybuzz: conjuncts, reph,
  vowel signs drawn before their consonant, stacked Thai marks, and the font's own mark
  positioning. They need a font that has them (`--font`); the bundled DejaVu has Arabic and
  Hebrew but not these. JasperReports 6.20's PDF exporter does not shape them, so their
  fixtures (54-devanagari, 55-thai) are compared by page count.
- Lines break at the Unicode line-break opportunities, measured with the shaped widths. Thai,
  Lao, Khmer and Myanmar have no spaces between words and no dictionary here: lines break
  before a leading vowel, after a syllable-final sign and at spaces, and never inside a cluster.
- PDF: the glyphs used after shaping are embedded and subsetted, and copying gives the
  characters as written: each glyph maps to the characters of its cluster (a ligature to all of
  them), and left-to-right runs whose glyphs are reordered (Devanagari) carry their text as
  `/ActualText`. `pdftotext` gives back the words of all four fixtures as written; in lines
  that mix directions it orders numbers and punctuation itself, as it does for JasperReports'
  PDFs.
- HTML and the chart pictures in XLSX and DOCX draw the shaped lines; HTML marks right-to-left
  lines `direction="rtl"`. Word documents mark right-to-left paragraphs `<w:bidi/>` (with Left
  and Right kept on the same side) and give complex-script runs their bold, italic and size
  (`bCs`, `iCs`, `szCs`); this goes beyond JasperReports' DOCX exporter, which writes neither.
  XLSX and CSV hold the text as written, as before.
- Chart titles, labels and legends with right-to-left or complex text are shaped too.
- Text in Latin, Greek, Cyrillic and the other simple scripts takes the same path as before:
  every existing fixture renders to the same bytes in every format.
- Fixtures can name the fonts they need in `fonts.txt` (`Family=file.ttf[:bold]`, the syntax
  of `--font`); `cargo test`, `tools/compare.py`, `tools/compare_sheets.py`, `tools/pdfua.sh`
  and `tools/pdfa.sh` register those that are installed. The PDF/UA workflow installs
  `fonts-freefont-ttf` for them.
- New dependencies: rustybuzz, unicode-bidi, unicode-script, unicode-linebreak and self_cell
  (which keeps each font's shaping tables next to its bytes, read once). The first three were
  already in the build through resvg.
- Speed: each font's shaping tables and shape plans are read once and kept, and a one-line
  text is shaped once for filling, exporting and drawing. 20,000 rows of the Arabic fixture take about
  0.6 s, of the Devanagari one about 0.7 s. Latin text pays one check per text for characters
  that need shaping (09-large: 2% more instructions).
- API: `print::PrintLine` has a new field, `shaped` (the line's glyphs when it is shaped).
  Code that builds a `PrintLine` itself no longer compiles; code that reads one is not
  affected. This breaks the letter of the 1.x promise for a type that is only meant to be read,
  so `PrintLine` is now `#[non_exhaustive]`: fields added later will not break anyone. The new `shape` module says whether a text needs shaping (`needs_shaping`), whether
  it runs right to left (`is_rtl`), and shapes a line (`line`).
- Still to do: hyphenation, fallback to another font for characters the chosen one lacks, and
  Arabic and Hebrew vowel marks that the font moves up or sideways can come out of `pdftotext`
  apart from their letter.

## 1.0.2

- VS Code extension: an icon, a README with an animation and a screenshot, and section names
  (`title`, `detail`, `row`...) now colored by every theme.
- No change to the engine: what 1.0.1 renders, 1.0.2 renders the same.

## 1.0.1

- The VS Code extension for `.ferro` is on the Visual Studio Marketplace
  (`cristianencarnacion.ferroreport`), published from the release workflow without a token.
- npm and PyPI packages are published through trusted publishing, without tokens.
- No change to the engine: what 1.0.0 renders, 1.0.1 renders the same.

## 1.0.0

The first stable release: the APIs, the command line, the HTTP API and the `.ferro` format are
now kept compatible within 1.x. Since 0.12:

### Data from SQL databases

- `render --db <url>` and `serve --db <url>` run the template's own SQL query, as JasperReports
  runs it over JDBC: `$P{}` as a bound parameter, `$P!{}` pasted into the text, `$X{IN}`,
  `$X{NOTIN}`, `$X{EQUAL}`, `$X{BETWEEN}` and the other clause functions. PostgreSQL,
  MySQL and MariaDB, SQL Server and SQLite; the URL can be the JDBC one the project already
  has. Rows stream from the database as pages are written.
- Subreports run their own queries on `$P{REPORT_CONNECTION}`.
- TLS follows libpq's `sslmode` (`disable`, `prefer`, `require`, `verify-ca`, `verify-full`,
  `sslrootcert`).
- The server gives the connection only to the templates of `--templates`, and a request cannot
  set a parameter that is pasted into the SQL (`$P!{}`).

### Expressions

- JasperReports' function library as Jaspersoft Studio lists it: 78 functions (`IF`, `SUM`,
  `ROUND_HALF_UP`, `DATEFORMAT`, `WORKDAY`, `NETWORKDAYS`, `WEEKNUM`...), checked on 265
  cases against JasperReports.
- `DATERANGE`, with relative ranges (`"MONTH-1"`) and fixed ones, `getStart()`/`getEnd()`,
  and in `$X{}` clauses.
- Groovy: lists, maps and ranges, closures (`findAll`, `collect`, `inject`, `sort`,
  `groupBy`...), `"${...}"` strings, `?.`, `**`, `<=>`, `in`, `as`, indexing, string
  helpers; checked on 128 cases against JasperReports. BigDecimal division keeps Groovy's scale.
- An expression that does not parse is reported with its line and column in the template.

### PDF signatures

- PAdES baseline B-B signatures: `--sign-key` and `--sign-cert` (PEM: RSA or ECDSA P-256) or a
  PKCS#12 file with `FERROREPORT_SIGN_PASSWORD`; `--sign-name`, `--sign-reason`,
  `--sign-location`, `--sign-contact`. `serve` takes the same options and signs every PDF it
  returns.
- Signed PDF/A-2b passes veraPDF on every fixture, and the signatures are verified with
  poppler's `pdfsig` and with pyHanko on every push.

### `.ferro` templates

- `import "parts.ferro"` shares definitions between templates (only from the template's own
  folder).
- `if : <expression>` prints its parts only when the expression is true, and leaves no gap when
  it is not.
- `each : <expression>` repeats its parts for every item of a list in the row.
- `render --watch` (`-w`) renders again whenever the template or its data change.
- A VS Code extension for `.ferro`: highlighting, snippets, comments and brackets
  (`editors/vscode`, attached to every release as a `.vsix`).

### Barcodes and images

- Every Barbecue type but PostNet: USPS, SCC-14, GTIN, shipment number, UCC-128 with
  `applicationIdentifierExpression`, random-weight UPC-A, Bookland, Code 39 extended and
  PDF417, matched bar for bar on 115 symbols Barbecue drew. PostNet is skipped with a warning
  (Barbecue draws it as bars of one height; barcode4j's POSTNET component is drawn).
- The default height of Barbecue's Code 128 family now matches Barbecue for long texts too.
- `scaleImage="RealHeight"` and `"RealSize"`: the element takes its height (and width) from the
  picture, as in JasperReports, and moves to the next page when it does not fit.

### Fixes

- A date with no pattern prints in the locale's short date and time, as JasperReports does.
- `WEEKDAY` counts from Monday unless asked otherwise.
- Control characters take no room and draw nothing; in Excel, C1 control characters are written
  as `?`, as JasperReports writes them.
- A report without pages exports the XLSX file JasperReports writes for it.
- Fuzzing found and fixed: an overflow in decimal arithmetic, a panic in sorting with an
  inconsistent comparison, and two inputs that took too long (`BASE`, `padLeft`).
- The minimum Rust version of the library is 1.86 (the 1.80 declared before was wrong); the
  command line needs 1.89.

### For contributors

- Fuzz targets for templates, expressions, rows and SQL queries (`fuzz/`), run every week in
  CI, with the files OSS-Fuzz needs.
- Fixtures 48 to 51 (SQL, the function library, the other Barbecue types, RealHeight and
  RealSize): 48 of the 51 render pixel for pixel like JasperReports (2 charts are close, the
  SQL one is checked from the same rows as JSON), and 49 export the same Excel and CSV.

### Known differences

- Charts follow JFreeChart's look closely but are not pixel-identical.
- Text is set left to right without shaping: right-to-left and complex scripts are not right
  yet, and there is no hyphenation.
- A PNG with a resolution other than 72 dpi in a `RealSize` element is drawn a point wider
  than JasperReports 7.1.1 draws it (as JasperReports 6.20.6 draws it).
- Not yet: scriptlets and other Java code, maps, ODS/ODT/PPTX, signatures with timestamps.

## 0.12.0 and earlier

The notes of every earlier release are on
[GitHub Releases](https://github.com/cristianEncarnacion/ferroreport/releases):

- **0.12.0:** PDF/A-2 and PDF/A-3 with attachments, AES-256 encryption, links, anchors and
  bookmarks in every format, Barbecue barcodes, `.ferro` without coordinates, `ferroreport
  migrate`, a limit on the size of a row.
- **0.11.0:** the `.ferro` template format and `ferroreport convert`, Word (DOCX) output,
  PDF417, SVG images, tagged PDFs checked against PDF/UA-1, JRXML 7.
- **0.10.0:** the nine missing chart types, RTF markup, HTML lists, more barcodes, PDF form
  fields, icon labels; checked against JasperReports 7.1.1's samples too.
- **0.9.0 and before:** the engine, Excel and CSV export, every chart type, subreports, tables,
  lists, crosstabs, streaming of large reports, HTML previews, the Java, Python, JavaScript and
  HTTP interfaces.
