<!-- @author Cristian Encarnacion -->
# Office exports: Word, PowerPoint and Excel

The same JRXML works with the CLI, Rust (`Format::Docx`, `Format::Pptx`, `Format::Xlsx`),
Python (`format="docx"`) and npm (`{ format: "docx" }`). For example, from the repository
root, with the CLI on PATH:

```sh
ferroreport render fixtures/01-employee-list/report.jrxml -d fixtures/01-employee-list/data.json --format docx -o employees.docx
ferroreport render fixtures/01-employee-list/report.jrxml -d fixtures/01-employee-list/data.json --format docx --docx-flow -o employees-flow.docx
ferroreport render fixtures/01-employee-list/report.jrxml -d fixtures/01-employee-list/data.json --format pptx -o employees.pptx
```

## What a template can ask of Office (1.10.0)

Excel reads JasperReports' own properties, so a template that uses them with JasperReports
gets the same workbook. Word and PowerPoint read ferroreport's, as JasperReports has none for
these. The names are constants of `ferroreport::office`.

| Property | On | Format | What it does |
|---|---|---|---|
| `ferroreport.export.docx.flow` | report | DOCX | A document that flows as text (also `--docx-flow`, `docxFlow`, `docx_flow`): paragraphs, Word headings, lists, tables |
| `ferroreport.export.docx.toc` | report | DOCX (flowing) | A table of contents of headings 1 to 3 at the start, filled in by Word when it opens the file |
| `ferroreport.export.docx.list` | text | DOCX (flowing) | Each line is a list item: `bullet` or `number` |
| `net.sf.jasperreports.export.accessibility.tag` | text | DOCX, PPTX | `h1` to `h6`: Word's *Heading 1* to *6* (outline levels in the paged layout); the first `h1` of a slide is its title; `th` marks a table's heading row |
| `ferroreport.export.pptx.notes` | text | PPTX | `true`: the text goes to the speaker notes of its slide |
| `ferroreport.export.pptx.tables` | report | PPTX | `true`: two or more rows of texts with the same columns are a native table (`a:tbl`) |
| `ferroreport.export.pptx.theme.dk1` ... `.folHlink` | report | PPTX | The twelve colors of the slide master's theme (`#RRGGBB`) |
| `ferroreport.export.pptx.theme.font.major`, `.font.minor` | report | PPTX | The theme's title and body fonts |
| `ferroreport.export.pptx.theme.name`, `.background` | report | PPTX | The theme's name and the master's background color |
| `net.sf.jasperreports.export.xls.formula` | text | XLSX | The cell's formula, without `=`; a `<propertyExpression>` is evaluated with the element |
| `net.sf.jasperreports.export.xls.auto.filter` | text | XLSX | `Start`, `End` or `Both`: the autofilter's first and last columns, from that row down to the last |
| `net.sf.jasperreports.export.xls.freeze.row.edge` | text | XLSX | `Top` or `Bottom`: the rows above or including the element's are frozen (first page) |
| `net.sf.jasperreports.export.xls.freeze.column.edge` | text | XLSX | `Left` or `Right`: the columns before or including the element's are frozen (first page) |
| `net.sf.jasperreports.export.xls.freeze.row`, `.freeze.column` | report | XLSX | The first row (`3`) and column (`B`) that scroll |
| `net.sf.jasperreports.export.xls.auto.fit.column` | report, text | XLSX | The column is as wide as its widest text |
| `net.sf.jasperreports.export.xls.pattern` | text | XLSX | The cell's Excel number format |
| `net.sf.jasperreports.export.xls.detect.cell.type` | report | XLSX, ODS | Numbers as numbers, with their pattern as a number format (`¤` is the currency of the report's locale: `"RD$"#,##0.00` in `es_DO`) |
| `isIgnorePagination` (attribute), `IS_IGNORE_PAGINATION` (parameter) | report | all | One page as tall as the content; the parameter wins |

A flowing Word document is filled as one page (as with `isIgnorePagination`) and paginated by
Word on the report's page size. Pass `IS_IGNORE_PAGINATION: false` to keep the report's pages;
a table that goes on over the next page then goes on in the same Word table, without the
heading row the page repeats (Word repeats its own).

`renderDocument` (npm), `render_document` (Python) and `Renderer::render_document_json`
(Rust) return the file with its pages and rows in one call; npm and Python take
`fonts: [{ family, data, bold, italic }]` for fonts of a render's own.

## Cold starts, ferroreport 1.10.0 and Node.js on Linux

The same harness and documents as the 1.9.0 run below, on Linux: median milliseconds for a
new process to produce one file, startup, library loading, reading UTF-8 JSON, layout,
compression and writing included. The `DOCX flow` rows are ferroreport's flowing Word document
(`--docx-flow`, filled as one page) against the same docx writer, whose document flows too.

| Workload | Format | Node library | Rust ms | Node ms | Node time / Rust time | Rust bytes | Node bytes |
|---|---|---|---:|---:|---:|---:|---:|
| 10 pages | DOCX | docx | 9.0 | 90.3 | 10.03× | 4619 | 9903 |
| 10 pages | PPTX | pptxgenjs | 8.6 | 77.2 | 8.98× | 17789 | 125016 |
| 10 pages | PDF | pdfkit | 8.4 | 106.0 | 12.62× | 5504 | 7255 |
| 10 pages | XLSX | exceljs | 7.6 | 202.2 | 26.61× | 5958 | 7824 |
| 10 pages | DOCX flow | docx | 7.2 | 79.3 | 11.01× | 4308 | 9904 |
| 1,000 rows | DOCX | docx | 17.0 | 273.1 | 16.06× | 45412 | 25431 |
| 1,000 rows | PPTX | pptxgenjs | 25.6 | 166.1 | 6.49× | 123673 | 2852756 |
| 1,000 rows | PDF | pdfkit | 14.4 | 198.9 | 13.81× | 37694 | 44474 |
| 1,000 rows | XLSX | exceljs | 22.4 | 297.8 | 13.29× | 41691 | 30894 |
| 1,000 rows | DOCX flow | docx | 18.8 | 305.7 | 16.26× | 14613 | 25432 |

Ubuntu 24.04 (kernel 6.18) in a container with 2 vCPUs of an Intel Xeon at 2.30 GHz and 8 GB of
RAM, Rust 1.97.0 (workspace release profile), Node.js 22.23.5, the library versions of the
setup command below, five rounds after one warm-up, in alternating order. The machine was
shared with other work. These numbers are not comparable with the Windows ones below: other
hardware, and process start-up costs much less on Linux.

`tools/verify_office.py` checked every output (50 and 3,200 text values in order in each DOCX,
PPTX and XLSX, the PDF page counts, and the 32 and 3,005 values of the flowing Word documents,
with the title, the column headings and the footer once). LibreOffice 24.2 opened every
ferroreport DOCX, PPTX and XLSX of both cases (`tools/check_libreoffice.py`, headless): 10 and 40
pages for the paged layouts, and 2 and 19 pages for the flowing documents, which LibreOffice
paginates on the report's page size. Word and
PowerPoint were not available on this machine; the Windows checks below are those of 1.9.0.
`cargo test -p ferroreport --lib ooxml::structure` validates the structure of the packages
without Office: well-formed parts with content types, every relationship and `r:id` resolved,
each content type's root element, and the schema's order of the children of the elements
Office is strict about (worksheets, styles, fonts, rich text runs, table cells, paragraph and
run properties, sections, presentations, masters and themes).

## Cold starts, ferroreport 1.9.0 and Node.js on Windows

Median milliseconds for a new process to produce one file, including startup,
library loading, reading UTF-8 JSON, layout, compression and writing the file.
This is the cold measurement from [bench_all.py](../tools/bench_all.py).
A service that keeps a renderer or JavaScript modules in memory has different costs.
The CLI parses a JRXML template on each invocation. Node uses the layout code in
[bench_office.cjs](../tools/bench_office.cjs), loading only the library being measured.
Each pair runs once before measurement, then five times in alternating order.
The OS file cache is left enabled. Files are overwritten in the same directory.

| Workload | Format | Node library | Rust ms | Node ms | Node time / Rust time | Rust bytes | Node bytes |
|---|---|---|---:|---:|---:|---:|---:|
| 10 pages | DOCX | docx | 81.4 | 250.6 | 3.08× | 4619 | 9906 |
| 10 pages | PPTX | pptxgenjs | 72.6 | 288.0 | 3.97× | 17587 | 125016 |
| 10 pages | PDF | pdfkit | 70.7 | 440.0 | 6.22× | 5503 | 7255 |
| 10 pages | XLSX | exceljs | 70.5 | 1664.2 | 23.61× | 5955 | 7824 |
| 1,000 rows | DOCX | docx | 90.4 | 428.1 | 4.74× | 45412 | 25433 |
| 1,000 rows | PPTX | pptxgenjs | 131.6 | 463.8 | 3.52× | 123469 | 2852756 |
| 1,000 rows | PDF | pdfkit | 96.9 | 536.9 | 5.54× | 37693 | 44474 |
| 1,000 rows | XLSX | exceljs | 113.7 | 1758.0 | 15.46× | 41690 | 30894 |

Windows 11 Pro x64 build 26300, Intel Core i7-13620H, 16 GB RAM, Rust 1.100.1
(MSVC, workspace release profile), Node.js 22.14.0. The library versions are pinned
in the setup command below. Results include filesystem and module-loading costs on
this machine. They do not predict server throughput.

The first case has one record per page, a bold heading, three text lines and a footer.
The second has 1,000 records in three columns, 25 per page, with repeated page and
column headings and a footer. Both use 612 × 792 pt pages. Amounts are preformatted
strings such as `RD$ 1200.00`. All writers read the same records, including
`¿Qué cambió?` and `José Muñoz`. The outputs share the same text and differ in formatting and compression.
PDFKit uses its built-in Helvetica. Word uses fixed-height tables for the report.
PowerPoint uses editable text boxes at the locations of the report cells. Excel uses
one sheet with repeated headings.

## Reproducing the run

On Linux or macOS, from the repository root:

```sh
cargo build --locked --release -p ferroreport-cli
npm install --prefix target/local/node --ignore-scripts --no-audit --no-fund docx@9.18.0 pptxgenjs@4.0.1 pdfkit@0.21.0 exceljs@4.4.0
NODE_PATH="$PWD/target/local/node/node_modules" node tools/bench_office.cjs target/release/ferroreport 5
python3 tools/verify_office.py   # uses Poppler's pdfinfo
python3 tools/check_libreoffice.py target/office/*-rust*.docx target/office/*-rust.pptx target/office/*-rust.xlsx
cargo test --offline -p ferroreport --lib ooxml::
```

PowerShell, from the repository root. Installation and dependency fetching are
one-time setup. Neither the measurements nor the tests require a network connection.

```powershell
cargo build --locked --release -p ferroreport-cli
npm install --prefix target/local/node --ignore-scripts --no-audit --no-fund docx@9.18.0 pptxgenjs@4.0.1 pdfkit@0.21.0 exceljs@4.4.0
$env:NODE_PATH = "$PWD\target\local\node\node_modules"
node tools/bench_office.cjs target/release/ferroreport.exe 5
py -3 tools/verify_office.py  # uses Poppler's pdfinfo
cargo test --offline -p ferroreport --lib ooxml::tests
# On Windows with desktop Word and PowerPoint
./tools/check_office.ps1
./tools/check_office.ps1 -Engine node
```

## What to check

The verifier checks the PDF page count and matches all 50 or 3,200 text values in each
DOCX, PPTX and XLSX against the expected sequence for that case.
The fixtures, JSON inputs and outputs go under `target/office`. The Office check opens
the files read-only via the installed applications and verifies the page or slide count,
all record identifiers in order, accents and the last amount. The Rust tests also check
page boundaries, repeated headings, relationships, content types, XML parsing, heading
levels and list labels across styled runs.

On Windows, Word 16.0 opened the two DOCX files from each generator with 10 and
40 pages. PowerPoint 16.0 opened the PPTX files with 10 and 40 slides. All eight
files passed the text checks above. Microsoft Open XML SDK 3.3.0's OpenXmlValidator
reported zero errors in 20 ferroreport packages (DOCX and PPTX for the two cases
and fixtures 01, 08, 15, 27, 46, 63, 71 and 96). This covers images reused across
drawings, styled cells, lists, links and tables that break across pages.
LibreOffice was not installed on that machine. XLSX style conformance was tracked
in [#298](https://github.com/cristianEncarnacion/ferroreport/issues/298), fixed in 1.10.0.
