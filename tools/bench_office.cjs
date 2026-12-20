// @author Cristian Encarnacion
// Cold-process benchmark, like tools/bench_all.py. See docs/office.md.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { performance } = require("node:perf_hooks");

const OUT = path.resolve("target/office");
const FORMATS = { docx: "docx", pptx: "pptxgenjs", pdf: "pdfkit", xlsx: "exceljs" };
// Variants of a format: the Rust options and the Node writer they are measured against. A
// flowing Word document (1.10.0) is compared with the same docx writer, which writes one too.
const VARIANTS = { "docx-flow": { format: "docx", args: ["--docx-flow"] } };
const CASES = { document: 10, report: 1000 };
const WIDTH = 612, HEIGHT = 792, MARGIN = 36, LINE = 24, PER_PAGE = 25;
const POINTS = 72, TWIPS = 20, SIZE = 11, TITLE = 16, FONT = "Arial";
const HEADER = "Resumen anual de operaciones";
const FOOTER = "Santo Domingo · República Dominicana";
const COLUMNS = ["Código", "Descripción", "Importe"];
const WIDTHS = [90, 310, 140];
const FIELDS = ["code", "description", "amount"];
const NOTE = "Año fiscal · revisión de José Muñoz";
const BODY = "¿Qué cambió? Aumentó la producción de café y piña.";
const isReport = name => name === "report";
const input = name => path.join(OUT, name + ".json");
const template = name => path.join(OUT, name + ".jrxml");
const output = (name, engine, fmt) => {
    const variant = VARIANTS[fmt];
    return variant ? path.join(OUT, name + "-" + engine + "-" + fmt.split("-")[1] + "." + variant.format)
        : path.join(OUT, name + "-" + engine + "." + fmt);
};
const sum = values => values.reduce((a, b) => a + b, 0);
const columnX = i => sum(WIDTHS.slice(0, i));

// Each run consumes the same UTF-8 records. The two layouts have identical
// page geometry, breaks, headings, column widths and repeated footers.
function prepare(name) {
    const table = isReport(name);
    const data = Array.from({ length: CASES[name] }, (_, i) => ({
        code: "R" + String(i + 1).padStart(4, "0"),
        description: table ? NOTE : BODY,
        amount: "RD$ " + (1200 + i) + ".00",
    }));
    fs.writeFileSync(input(name), JSON.stringify(data));
    function field(value, x, y, w, size, bold) {
        const tag = FIELDS.includes(value) ? "textField" : "staticText";
        const content = tag === "textField"
            ? '<textFieldExpression>$F{' + value + '}</textFieldExpression>'
            : '<text>' + value + '</text>';
        return '<' + tag + '><reportElement x="' + x + '" y="' + y + '" width="' + w +
            '" height="' + LINE + '"/><textElement><font fontName="' + FONT +
            '" size="' + size + '" isBold="' + bold + '"/></textElement>' + content + '</' + tag + '>';
    }
    const full = (v, y = 0, title = false) => field(v, 0, y, sum(WIDTHS), title ? TITLE : SIZE, title);
    const row = (values, bold) => values.map((v, i) => field(v, columnX(i), 0, WIDTHS[i], SIZE, bold)).join("");
    const band = (tag, h, body) => '<' + tag + '><band height="' + h + '">' + body + '</band></' + tag + '>';
    // Leave half a line unused to avoid a break based on rounding at the page edge.
    const bottom = HEIGHT - MARGIN - (PER_PAGE + 4.5) * LINE;
    const xml = '<jasperReport name="office" pageWidth="' + WIDTH + '" pageHeight="' + HEIGHT +
        '" columnWidth="' + sum(WIDTHS) + '" leftMargin="' + MARGIN + '" rightMargin="' + MARGIN +
        '" topMargin="' + MARGIN + '" bottomMargin="' + bottom + '">' +
        FIELDS.map(f => '<field name="' + f + '" class="java.lang.String"/>').join("") +
        band("pageHeader", LINE * 2, full(HEADER, 0, true)) +
        (table ? band("columnHeader", LINE, row(COLUMNS, true)) : "") +
        band("detail", table ? LINE : PER_PAGE * LINE, table ? row(FIELDS, false) :
            FIELDS.map((v, i) => full(v, i * LINE)).join("")) +
        band("pageFooter", LINE, full(FOOTER)) + '</jasperReport>';
    fs.writeFileSync(template(name), xml);
}

function pages(name) {
    const data = JSON.parse(fs.readFileSync(input(name), "utf8"));
    const table = isReport(name), count = table ? PER_PAGE : 1;
    const result = [];
    for (let i = 0; i < data.length; i += count) {
        const page = [{ cells: [HEADER], bold: true, size: TITLE, height: LINE * 2 }];
        if (table) page.push({ cells: COLUMNS, bold: true });
        for (const r of data.slice(i, i + count)) {
            const cells = FIELDS.map(key => r[key]);
            if (table) page.push({ cells });
            else for (const cell of cells) page.push({ cells: [cell] });
        }
        page.push({ cells: [FOOTER], gap: (table ? 0.5 : PER_PAGE - FIELDS.length + 1.5) * LINE });
        result.push(page);
    }
    return result;
}

async function word(pages, file) {
    const d = require("docx");
    const children = [];
    const width = size => ({ size: size * TWIPS, type: d.WidthType.DXA });
    const para = (text, r, pageBreakBefore = false) => new d.Paragraph({
        pageBreakBefore, spacing: { before: (r.gap || 0) * TWIPS, after: 0, line: (r.height || LINE) * TWIPS,
            lineRule: d.LineRuleType.EXACT },
        children: [new d.TextRun({ text, font: FONT, bold: r.bold, size: (r.size || SIZE) * 2 })],
    });
    for (const page of pages) {
        children.push(para(HEADER, page[0], children.length > 0));
        const rows = page.slice(1, -1);
        if (rows[0].cells.length > 1) {
            children.push(new d.Table({
                width: width(sum(WIDTHS)), columnWidths: WIDTHS.map(w => w * TWIPS),
                layout: d.TableLayoutType.FIXED,
                rows: rows.map(r => new d.TableRow({
                    cantSplit: true, tableHeader: r.bold,
                    height: { value: LINE * TWIPS, rule: d.HeightRule.EXACT },
                    children: r.cells.map((text, i) => new d.TableCell({
                        width: width(WIDTHS[i]), children: [para(text, { ...r, height: SIZE * 1.5 })],
                    })),
                })),
            }));
        } else for (const r of rows) children.push(para(r.cells[0], r));
        children.push(para(FOOTER, page.at(-1)));
    }
    const m = MARGIN * TWIPS;
    const page = { size: { width: WIDTH * TWIPS, height: HEIGHT * TWIPS },
        margin: { top: m, right: m, bottom: m, left: m, header: 0, footer: 0 } };
    const doc = new d.Document({ sections: [{ properties: { page }, children }] });
    fs.writeFileSync(file, await d.Packer.toBuffer(doc));
}

function position(page, draw) {
    let y = MARGIN;
    for (const r of page) {
        y += r.gap || 0;
        r.cells.forEach((text, i) => draw(text, MARGIN + columnX(i), y,
            r.cells.length === 1 ? sum(WIDTHS) : WIDTHS[i], r.size || SIZE, !!r.bold));
        y += r.height || LINE;
    }
}

async function slides(pages, file) {
    const PptxGenJS = require("pptxgenjs");
    const pptx = new PptxGenJS();
    pptx.defineLayout({ name: "Report", width: WIDTH / POINTS, height: HEIGHT / POINTS });
    pptx.layout = "Report";
    for (const page of pages) {
        const slide = pptx.addSlide();
        position(page, (text, x, y, w, fontSize, bold) => slide.addText(text, {
            x: x / POINTS, y: y / POINTS, w: w / POINTS, h: LINE / POINTS,
            margin: 0, valign: "top", fontFace: FONT, fontSize, bold,
        }));
    }
    await pptx.writeFile({ fileName: file, compression: true });
}

async function pdf(pages, file) {
    const PDFDocument = require("pdfkit");
    const doc = new PDFDocument({ autoFirstPage: false });
    const stream = fs.createWriteStream(file);
    const done = require("node:stream/promises").finished(stream);
    doc.pipe(stream);
    for (const page of pages) {
        doc.addPage({ size: [WIDTH, HEIGHT], margin: 0 });
        position(page, (text, x, y, w, size, bold) => {
            doc.font(bold ? "Helvetica-Bold" : "Helvetica").fontSize(size).text(text, x, y, { width: w });
        });
    }
    doc.end();
    await done;
}

async function sheet(pages, file) {
    const ExcelJS = require("exceljs");
    const book = new ExcelJS.Workbook();
    const ws = book.addWorksheet("Report");
    ws.columns = WIDTHS.map(w => ({ width: w / (SIZE / 2) }));
    for (const page of pages) {
        for (const r of page) {
            if (r.gap) ws.addRow([]).height = r.gap;
            const row = ws.addRow(r.cells);
            row.height = r.height || LINE;
            row.font = { name: FONT, size: r.size || SIZE, bold: r.bold };
            if (r.cells.length === 1) ws.mergeCells(row.number, 1, row.number, WIDTHS.length);
        }
        ws.lastRow.addPageBreak();
    }
    await book.xlsx.writeFile(file);
}

function measure(bin, rounds) {
    if (!Number.isInteger(rounds) || rounds < 1) throw Error("Expected a positive iteration count");
    fs.mkdirSync(OUT, { recursive: true });
    console.log("case format rust_ms node_ms rust_bytes node_bytes");
    for (const name of Object.keys(CASES)) {
        prepare(name);
        for (const fmt of [...Object.keys(FORMATS), ...Object.keys(VARIANTS)]) {
            const rust = output(name, "rust", fmt), node = output(name, "node", fmt);
            const { format = fmt, args = [] } = VARIANTS[fmt] || {};
            const cmds = [[bin, "render", template(name), "-d", input(name), "--format", format, ...args, "-o", rust],
                [process.execPath, __filename, "--node", name, format, node]];
            const times = [[], []];
            for (let i = 0; i <= rounds; i++) {
                for (const j of i % 2 ? [1, 0] : [0, 1]) {
                    const [exe, ...args] = cmds[j];
                    const start = performance.now();
                    const run = spawnSync(exe, args, { encoding: "utf8", windowsHide: true });
                    const elapsed = performance.now() - start;
                    if (run.status !== 0) throw run.error || Error(run.stderr || run.stdout);
                    if (i) times[j].push(elapsed);
                }
            }
            const median = a => {
                a.sort((a, b) => a - b);
                return ((a[Math.floor(rounds / 2)] + a[Math.floor((rounds - 1) / 2)]) / 2).toFixed(1);
            };
            console.log(name, fmt, ...times.map(median), ...[rust, node].map(f => fs.statSync(f).size));
        }
    }
}

const [command, arg, format, dest] = process.argv.slice(2);
if (command === "--node") {
    const writers = { docx: word, pptx: slides, pdf, xlsx: sheet };
    writers[format](pages(arg), dest).catch(e => { console.error(e); process.exitCode = 1; });
} else {
    measure(command || "target/release/ferroreport", Number(arg || 5));
}
