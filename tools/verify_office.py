# @author Cristian Encarnacion
"""Check all benchmark outputs outside the timed loop. Requires Poppler's pdfinfo."""
import json
import re
import subprocess
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1] / "target" / "office"
CASES = {"document": 10, "report": 40}
TITLE = "Resumen anual de operaciones"
FOOTER = "Santo Domingo · República Dominicana"
COLUMNS = ["Código", "Descripción", "Importe"]


def cells(book):
    shared = []
    if "xl/sharedStrings.xml" in book.namelist():
        shared = ["".join(item.itertext()) for item in ET.fromstring(book.read("xl/sharedStrings.xml"))]
    sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
    for cell in sheet.iterfind(".//{*}c"):
        if cell.get("t") == "s":
            yield shared[int(cell.findtext("{*}v"))]
        else:
            for text in cell.iterfind(".//{*}t"):
                yield text.text


def check(file, expected, pages):
    if file.suffix == ".pdf":
        info = subprocess.check_output(["pdfinfo", str(file)], encoding="utf-8", errors="replace")
        count = int(re.search(r"^Pages:\s+(\d+)", info, re.M)[1])
        if count != pages:
            raise ValueError(f"{file}: {count} pages, expected {pages}")
        return
    with ZipFile(file) as book:
        if file.suffix == ".xlsx":
            actual = list(filter(None, cells(book)))
        else:
            parts = ["word/document.xml"]
            if file.suffix == ".pptx":
                parts = [f"ppt/slides/slide{n}.xml" for n in range(1, pages + 1)]
            actual = [t.text for part in parts for t in ET.fromstring(book.read(part)).iterfind(".//{*}t") if t.text]
    if actual != expected:
        index = next((i for i, (a, b) in enumerate(zip(actual, expected)) if a != b), min(len(actual), len(expected)))
        raise ValueError(f"{file}: item {index}, got {actual[index:index+2]}, expected {expected[index:index+2]}")


def main():
    for case, pages in CASES.items():
        rows = json.loads((ROOT / f"{case}.json").read_text(encoding="utf-8"))
        per_page = len(rows) // pages
        expected = []
        for offset in range(0, len(rows), per_page):
            expected.append(TITLE)
            if case == "report":
                expected.extend(COLUMNS)
            for row in rows[offset:offset + per_page]:
                expected.extend([row["code"], row["description"], row["amount"]])
            expected.append(FOOTER)
        for engine in ("rust", "node"):
            for fmt in ("docx", "pptx", "pdf", "xlsx"):
                check(ROOT / f"{case}-{engine}.{fmt}", expected, pages)
            print(f"{case} {engine}: {pages} PDF pages, {len(expected)} text values per Office format")
        # The flowing Word document (1.10.0) is filled as one page: the title and the column
        # headings once at the top (Word repeats the heading row), the footer once at the end.
        flowing = [TITLE] + (COLUMNS if case == "report" else [])
        for row in rows:
            flowing.extend([row["code"], row["description"], row["amount"]])
        flowing.append(FOOTER)
        check(ROOT / f"{case}-rust-flow.docx", flowing, 1)
        print(f"{case} rust flow: {len(flowing)} text values in one flowing Word document")


if __name__ == "__main__":
    main()
