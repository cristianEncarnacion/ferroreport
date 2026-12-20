#!/usr/bin/env python3
# @author Cristian Encarnacion
"""Opens Office files in LibreOffice (headless) and reports what it read: the pages of the PDF
it prints from each DOCX, PPTX and XLSX, and, for workbooks, the values of the cells after it
calculates their formulas. A file LibreOffice cannot open makes the script exit with 1.

    python3 tools/check_libreoffice.py target/office/*.docx target/office/*.pptx
    python3 tools/check_libreoffice.py --csv book.xlsx      # also prints the first sheet as CSV

Needs soffice (LibreOffice) and Poppler's pdfinfo on the PATH. No network is used. Each file
is converted in its own temporary profile, so a LibreOffice already open is not disturbed.
"""
import argparse
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

SOFFICE = "soffice"
PDFINFO = "pdfinfo"
TIMEOUT_SECONDS = 180


def convert(path: Path, target: str, out: Path, profile: Path) -> Path:
    """The file LibreOffice writes for `path` in format `target` (pdf, csv), in `out`."""
    cmd = [SOFFICE, f"-env:UserInstallation={profile.as_uri()}", "--headless", "--norestore",
           "--convert-to", target, "--outdir", str(out), str(path)]
    run = subprocess.run(cmd, capture_output=True, text=True, timeout=TIMEOUT_SECONDS)
    result = out / (path.stem + "." + target.split(":")[0])
    if run.returncode != 0 or not result.exists():
        raise RuntimeError(f"{path.name}: LibreOffice could not convert it: {(run.stderr or run.stdout).strip()[-300:]}")
    return result


def pages(pdf: Path) -> int:
    info = subprocess.check_output([PDFINFO, str(pdf)], encoding="utf-8", errors="replace")
    return int(re.search(r"^Pages:\s+(\d+)", info, re.M)[1])


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("files", nargs="+", type=Path)
    ap.add_argument("--csv", action="store_true", help="print the first sheet of each workbook as CSV")
    args = ap.parse_args()
    for tool in (SOFFICE, PDFINFO):
        if shutil.which(tool) is None:
            sys.exit(f"check_libreoffice: {tool} is not on the PATH")
    failed = 0
    for path in args.files:
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            try:
                pdf = convert(path, "pdf", tmp, tmp / "profile")
                line = f"{path.name}: opened, {pages(pdf)} pages printed"
                if path.suffix.lower() == ".xlsx" and args.csv:
                    csv = convert(path, "csv:Text - txt - csv (StarCalc):44,34,76,1", tmp, tmp / "profile")
                    line += "\n" + csv.read_text(encoding="utf-8", errors="replace")
                print(line)
            except (RuntimeError, subprocess.SubprocessError) as e:
                failed += 1
                print(f"{path.name}: FAILED: {e}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
