#!/usr/bin/env python3
"""What this build prints differently from a previous ferroreport (a release, or any binary).

    python3 tools/compat.py --old 1.3.0                  # against the 1.3.0 release
    python3 tools/compat.py --old path/to/ferroreport    # against another build
    python3 tools/compat.py --old 1.3.0 --new path/to/ferroreport --xlsx --strict
    python3 tools/compat.py --old 1.3.0 --base path/to/ferroreport   # and since the base commit

Within 1.x the output may only move closer to what JasperReports prints (Stability in the
README). tools/compare.py checks against JasperReports itself; this checks against the previous
release, so a reviewer sees what a pull request, or a release, changes.

Once main gathers changes for the next release, every pull request shows them again against the
release. --base takes the build of the commit a pull request starts from (its base): the report
then lists first what changed since the base, which is what the pull request itself changes,
and the changes since the release after it, as context, each marked as already on the base or
not.

Every fixture in fixtures/ and every template in examples/ is rendered by every binary, with
the options of tools/compare.py (--now, rows, parameters, fonts.txt, fontsets.txt, resources),
to PDF and CSV (and XLSX with --xlsx). Then:

  - the page count;
  - every page's pixels, as tools/compare.py compares them (100 DPI; a page differs when over
    0.15% of its ink does);
  - the CSV text, exactly;
  - with --xlsx, every part of the workbook except docProps/ (which names the version).

The PDF bytes are not compared: the producer string names the version.

A version for --old, --base or --new (1.3.0 or v1.3.0) is downloaded from GitHub Releases, the
archive for this platform (ferroreport-linux-x86_64.tar.gz on CI), and checked against the
release's SHA256SUMS before it is unpacked; it is kept in target/compat-releases/.

Writes target/compat/report.md (one row per template), target/compat/results.json, and a diff
picture of every page that changed (red: only in the old output, blue: only in the new one;
base-diff-N.png against the base). A template whose comparison raises an error (a PDF that
pdftoppm cannot read, say) is listed under "Failed templates" and the others are still compared.
Exits with 1 when a binary is missing, a download fails or a template could not be compared;
with --strict, also when anything changed (since the base when there is one).
"""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import traceback
import urllib.error
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compare import MATCH_THRESHOLD, NOW, diff_page, fixture_args, load, rasterize_with_diagnostics  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
REPO = "cristianEncarnacion/ferroreport"
VERSION = re.compile(r"^v?(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)$")
TIMEOUT = 300  # seconds for one render


# --- The binaries ---------------------------------------------------------------------------

def release_asset() -> str:
    """The name of the release archive that runs here."""
    system, machine = platform.system(), platform.machine().lower()
    arch = {"x86_64": "x86_64", "amd64": "x86_64", "arm64": "aarch64", "aarch64": "aarch64"}.get(machine)
    if system == "Linux" and arch:
        return f"ferroreport-linux-{arch}.tar.gz"
    if system == "Darwin" and arch:
        return f"ferroreport-macos-{arch}.tar.gz"
    if system == "Windows" and arch == "x86_64":
        return f"ferroreport-windows-{arch}.zip"
    sys.exit(f"compat: no release archive for {system} {machine}; pass --old the path of a binary")


def fetch(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": "ferroreport-compat"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


def download(version: str, cache: Path) -> Path:
    """The `ferroreport` binary of a release, downloaded once and checked against SHA256SUMS."""
    asset = release_asset()
    folder = cache / version
    windows = asset.endswith(".zip")
    stem = asset.removesuffix(".zip" if windows else ".tar.gz")
    binary = folder / stem / ("ferroreport.exe" if windows else "ferroreport")
    if binary.exists():
        return binary
    base = f"https://github.com/{REPO}/releases/download/v{version}"
    instead = "pass the path of a ferroreport binary instead"
    print(f"Downloading {asset} of {version}...", file=sys.stderr)

    def get(name: str) -> bytes:
        try:
            return fetch(f"{base}/{name}")
        except urllib.error.HTTPError as e:
            if e.code == 404:
                sys.exit(f"compat: {base}/{name} is not found: release {version} does not exist or has no "
                         f"{name}; {instead}")
            sys.exit(f"compat: cannot download {name} of release {version} from {base}: {e}")
        except OSError as e:
            sys.exit(f"compat: cannot download {name} of release {version} from {base}: {e}")

    sums = get("SHA256SUMS").decode()
    listed = [line.split()[-1].lstrip("*") for line in sums.splitlines() if len(line.split()) >= 2]
    expected = next((line.split()[0] for line in sums.splitlines() if line.split()[-1:] in ([asset], ["*" + asset])), None)
    if expected is None:
        sys.exit(f"compat: the SHA256SUMS of release {version} does not list {asset} "
                 f"(it lists {', '.join(listed) or 'nothing'}); {instead}")
    archive = get(asset)
    actual = hashlib.sha256(archive).hexdigest()
    if actual != expected:
        sys.exit(f"compat: {asset} of {version} does not match SHA256SUMS ({actual}, expected {expected})")
    folder.mkdir(parents=True, exist_ok=True)
    archive_path = folder / asset
    archive_path.write_bytes(archive)
    # Only the binary is taken out, by its known name: nothing else in the archive is written.
    member = binary.relative_to(folder).as_posix()
    if windows:
        try:
            with zipfile.ZipFile(archive_path) as archive_file:
                data = archive_file.read(member)
        except (KeyError, zipfile.BadZipFile) as e:
            sys.exit(f"compat: cannot unpack {member} from {asset} ({e}); {instead}")
        binary.parent.mkdir(parents=True, exist_ok=True)
        binary.write_bytes(data)
        return binary
    try:
        with tarfile.open(archive_path) as tar:
            try:
                info = tar.getmember(member)
            except KeyError:
                names = tar.getnames()
                shown = ", ".join(names[:8]) + (f" and {len(names) - 8} more" if len(names) > 8 else "")
                sys.exit(f"compat: {asset} of release {version} has no {member} "
                         f"(it holds {shown or 'nothing'}); {instead}")
            if not info.isfile():
                sys.exit(f"compat: {member} in {asset} of release {version} is not a file; {instead}")
            binary.parent.mkdir(parents=True, exist_ok=True)
            with tar.extractfile(info) as src, open(binary, "wb") as dst:
                shutil.copyfileobj(src, dst)
    except tarfile.TarError as e:
        binary.unlink(missing_ok=True)
        reason = str(e).splitlines()[0].rstrip(":")
        sys.exit(f"compat: cannot unpack {asset} of release {version} ({reason}): it is not a "
                 f".tar.gz archive; {instead}")
    binary.chmod(0o755)
    return binary


def resolve(spec: str, cache: Path) -> tuple:
    """(binary, label) for --old/--new: a path, or a release version."""
    path = Path(spec)
    if path.exists():
        return path.resolve(), spec
    m = VERSION.match(spec)
    if m:
        return download(m.group(1), cache), m.group(1)
    sys.exit(f"compat: {spec} is neither a ferroreport binary nor a version such as 1.3.0")


def version_of(binary: Path) -> str:
    try:
        p = subprocess.run([str(binary), "--version"], capture_output=True, text=True, timeout=30)
    except OSError as e:
        sys.exit(f"compat: cannot run {binary}: {e}")
    return (p.stdout or p.stderr).strip()


# --- The templates --------------------------------------------------------------------------

def flat_rows(folder: Path, stem: str):
    """The rows of a flat example: <name>.json, or else those of the example its name starts
    with (invoices-short.ferro takes invoices.json), as crates/ferroreport/tests/examples.rs."""
    while True:
        if (folder / f"{stem}.json").exists():
            return folder / f"{stem}.json"
        if "-" not in stem:
            return None
        stem = stem[: stem.rfind("-")]


def is_report(ferro: Path) -> bool:
    """False for a .ferro file of styles and parts for others to import."""
    for line in ferro.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line and not line.startswith("//"):
            return not (line.startswith("styles") or line.startswith("jasperTemplate"))
    return True


def templates() -> list:
    """(name, template, function(out) -> options) for every fixture and example."""
    found = []
    for fx in sorted((ROOT / "fixtures").iterdir()):
        if (fx / "report.jrxml").exists():
            found.append((f"fixtures/{fx.name}", fx / "report.jrxml", lambda out, fx=fx: fixture_args(fx, out)))

    def options(rows, params):
        return lambda out: (["-d", str(rows)] if rows else []) + (["-p", str(params)] if params else [])

    for path in sorted((ROOT / "examples").iterdir()):
        if path.is_dir():
            template = next((path / f for f in ("report.jrxml", "report.ferro") if (path / f).exists()), None)
            if template:
                rows, params = path / "data.json", path / "params.json"
                found.append((f"examples/{path.name}", template, options(rows if rows.exists() else None, params if params.exists() else None)))
        elif path.suffix == ".ferro" and is_report(path):
            found.append((f"examples/{path.name}", path, options(flat_rows(path.parent, path.stem), None)))
    return found


# --- Comparing ------------------------------------------------------------------------------

def render(binary: Path, template: Path, output: Path, options: list):
    """None when it rendered, else what went wrong."""
    cmd = [str(binary), "render", str(template), "-o", str(output), "-q", "--now", NOW] + options
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=TIMEOUT)
    except subprocess.TimeoutExpired:
        return f"timed out after {TIMEOUT} s"
    if p.returncode != 0 or not output.exists():
        lines = (p.stderr or p.stdout).strip().splitlines()
        return lines[-1] if lines else f"exit {p.returncode}"
    return None


def compare_pages(old: list, new: list, out: Path, prefix: str) -> dict:
    """Pages and pixels of two PDFs, given as their page pictures; a diff picture in `out`
    (prefix + diff-N.png) for every page that differs."""
    shares = []
    for i in range(max(len(old), len(new))):
        a = load(old[i]) if i < len(old) else None
        b = load(new[i]) if i < len(new) else None
        # A page only one of them has is compared with a blank page of its size.
        a = a if a is not None else np.full(b.shape, 255, np.int16)
        b = b if b is not None else np.full(a.shape, 255, np.int16)
        picture = out / f"{prefix}diff-{i + 1}.png"
        share = diff_page(a, b, picture)
        if share <= MATCH_THRESHOLD and i < min(len(old), len(new)):
            picture.unlink()
        shares.append(share)
    worst = max(range(len(shares)), key=shares.__getitem__) if shares else None
    return {
        "pages_old": len(old),
        "pages_new": len(new),
        "pages_differing": sum(s > MATCH_THRESHOLD for s in shares),
        "worst_page": worst + 1 if worst is not None else None,
        "worst_page_diff": round(shares[worst], 5) if worst is not None else 0.0,
    }


def first_difference(old: str, new: str):
    """(line, old line, new line) of the first line that differs, or None."""
    a, b = old.splitlines(), new.splitlines()
    for i in range(max(len(a), len(b))):
        la = a[i] if i < len(a) else None
        lb = b[i] if i < len(b) else None
        if la != lb:
            return {"line": i + 1, "old": la, "new": lb}
    if old != new:  # only the line endings or the final newline
        return {"line": len(a) + 1, "old": repr(old[-2:]), "new": repr(new[-2:])}
    return None


def xlsx_parts(path: Path) -> dict:
    with zipfile.ZipFile(path) as z:
        return {n: z.read(n) for n in z.namelist() if not n.startswith("docProps/")}


def compare_outputs(out: Path, side: str, formats: list, failed: dict, pages, prefix: str) -> dict:
    """What the new outputs of a template change from those of `side` (old or base)."""
    res, changes = {}, []
    for fmt in formats:
        o, n = f"{side}.{fmt}", f"new.{fmt}"
        if o in failed and n in failed:
            continue
        if o in failed or n in failed:
            changes.append(f"{fmt}: renders in {'new only' if o in failed else side + ' only'}")
            continue
        if fmt == "pdf":
            res.update(compare_pages(pages(side), pages("new"), out, prefix))
            if res["pages_old"] != res["pages_new"]:
                changes.append("pages")
            if res["worst_page_diff"] > MATCH_THRESHOLD:
                changes.append("pixels")
        elif fmt == "csv":
            diff = first_difference((out / o).read_text(encoding="utf-8"), (out / n).read_text(encoding="utf-8"))
            if diff:
                res["csv_difference"] = diff
                changes.append("csv")
        else:
            a, b = xlsx_parts(out / o), xlsx_parts(out / n)
            parts = sorted(p for p in set(a) | set(b) if a.get(p) != b.get(p))
            if parts:
                res["xlsx_parts"] = parts
                changes.append("xlsx")
    res["changes"] = changes
    if changes:
        res["result"] = "changed"
    elif any(k.split(".")[0] in (side, "new") for k in failed):
        res["result"] = "fails in both"
    else:
        res["result"] = "same"
    return res


def compare(item, binaries: dict, out_root: Path, dpi: int, xlsx: bool) -> dict:
    """A template rendered by every binary ({"old", "new"} and maybe "base"), the new outputs
    compared with the old ones (at the top of the row) and with the base ones (under "base")."""
    name, template, options = item
    out = out_root / name
    out.mkdir(parents=True, exist_ok=True)
    opts = options(out)
    row = {"template": name}
    formats = ["pdf", "csv"] + (["xlsx"] if xlsx else [])
    failed = {}
    for fmt in formats:
        for side, binary in binaries.items():
            err = render(binary, template, out / f"{side}.{fmt}", opts)
            if err:
                failed[f"{side}.{fmt}"] = err
    if failed:
        row["errors"] = failed
    with tempfile.TemporaryDirectory() as tmp:
        drawn = {}

        fonts = {}

        def pages(side):
            """The page pictures of a side's PDF, drawn once; pdftoppm's font messages are kept
            with the side they came from (#299)."""
            if side not in drawn:
                drawn[side], messages = rasterize_with_diagnostics(out / f"{side}.pdf", dpi, Path(tmp) / side)
                if messages:
                    fonts[side] = messages
            return drawn[side]

        row.update(compare_outputs(out, "old", formats, failed, pages, ""))
        if "base" in binaries:
            row["base"] = compare_outputs(out, "base", formats, failed, pages, "base-")
        if fonts:
            row["rasterizer"] = fonts
    return row


def compare_or_fail(item, *args) -> dict:
    """compare(), or a row that says why the template could not be compared: one template
    that raises (a PDF pdftoppm cannot read, say) does not lose the others."""
    try:
        return compare(item, *args)
    except Exception as e:  # noqa: BLE001 - reported in the row, and the traceback on stderr
        print(f"compat: {item[0]} could not be compared:\n{traceback.format_exc()}", file=sys.stderr)
        if isinstance(e, subprocess.CalledProcessError):
            files = [Path(a).name for a in e.cmd if str(a).endswith(".pdf")]
            failure = f"{Path(e.cmd[0]).name} exited with {e.returncode}" + (f" on {', '.join(files)}" if files else "")
        else:
            failure = f"{type(e).__name__}: {e}"
        return {"template": item[0], "result": "error", "changes": [], "failure": failure}


# --- The report -----------------------------------------------------------------------------

def cell(text, width=70) -> str:
    if text is None:
        return "(no line)"
    text = str(text)
    if len(text) > width:
        text = text[: width - 1] + "…"
    return "`" + text.replace("`", "'").replace("|", "\\|") + "`" if text else "(empty)"


def counts(rows, key=None) -> dict:
    """How many templates have each result, since the old binary or (key "base") the base."""
    found = {"same": 0, "changed": 0, "fails in both": 0, "error": 0}
    for r in rows:
        c = r if key is None or r["result"] == "error" else r[key]
        found[c["result"]] += 1
    return found


def summary(rows, key=None) -> str:
    n = counts(rows, key)
    return (
        f"{len(rows)} templates: {n['same']} the same, {n['changed']} changed"
        + (f", {n['fails in both']} failing in both" if n["fails in both"] else "")
        + (f", {n['error']} could not be compared (below)" if n["error"] else "")
    )


def table(rows, key=None, mark=None) -> list:
    """The table of a comparison: the old one (key None) or the base one (key "base"), with the
    diff pictures it wrote. `mark(row)` adds a note to the result of a changed template."""
    prefix = "base-" if key else ""
    lines = [
        "| Template | Result | Pages | Worst page | First CSV difference |",
        "|---|---|---|---|---|",
    ]
    for r in rows:
        if r["result"] == "error":
            lines.append(f"| {r['template']} | could not be compared: {cell(r['failure'], 60)} |  |  |  |")
            continue
        c = r if key is None else r[key]
        pages = f"{c['pages_old']} → {c['pages_new']}" if "pages_old" in c and c["pages_old"] != c["pages_new"] else str(c.get("pages_new", c.get("pages_old", "")))
        worst = ""
        if c.get("worst_page_diff", 0) > MATCH_THRESHOLD:
            pic = f"{r['template']}/{prefix}diff-{c['worst_page']}.png"
            worst = f"[page {c['worst_page']}: {c['worst_page_diff']:.2%}]({pic})"
            if c["pages_differing"] > 1:
                worst += f" ({c['pages_differing']} pages)"
        csv = ""
        if "csv_difference" in c:
            d = c["csv_difference"]
            csv = f"line {d['line']}: {cell(d['old'])} → {cell(d['new'])}"
        result = c["result"]
        notes = [ch for ch in c["changes"] if ch not in ("pages", "pixels", "csv")]
        if c.get("xlsx_parts"):
            notes = [n for n in notes if n != "xlsx"] + ["xlsx: " + ", ".join(c["xlsx_parts"][:3])]
        if notes:
            result += ": " + "; ".join(notes)
        if c["result"] != "changed" and r.get("errors"):
            result += ": " + cell(next(iter(r["errors"].values())), 60)
        if mark and c["result"] == "changed":
            result += f" ({mark(r)})"
        lines.append(f"| {r['template']} | {result} | {pages} | {worst} | {csv} |")
    return lines


def markdown(rows, labels: dict, xlsx: bool) -> str:
    """The report; `labels` maps old, new and maybe base to (label, version)."""
    base = "base" in labels
    how = (
        f"Every fixture and example, rendered by each to PDF and CSV{' and XLSX' if xlsx else ''}. "
        f"A template changed when its page count, the pixels of a page (over "
        f"{MATCH_THRESHOLD:.2%} of its ink, at 100 DPI, as tools/compare.py) or its CSV text"
        f"{', or a part of its workbook' if xlsx else ''} differs. "
        "Diff pictures: red is only in the old output (or the base's), blue only in the new one."
    )
    lines = ["# What this pull request changes" if base else "# What changed since the previous release", ""]
    for side, name in (("base", "base"), ("old", "release" if base else "old"), ("new", "new")):
        if side in labels:
            lines.append(f"- {name}: `{labels[side][0]}` ({labels[side][1]})")
    lines += ["", how, ""]
    if base:
        compared = [r for r in rows if r["result"] != "error"]
        changed = [r for r in compared if r["base"]["result"] == "changed"]
        lines += [f"**Since the base ({labels['base'][0]}), {summary(rows, 'base')}.**", ""]
        if changed:
            lines += table(changed, "base")
        else:
            lines.append("No template prints differently from the base.")
        old = labels["old"][0]
        on_base = [r for r in compared if r["result"] == "changed" and r["base"]["result"] == "same"]
        since = sum(r["result"] == "changed" for r in compared)
        lines += [
            "",
            f"## Since the release {old}",
            "",
            f"For context: **{summary(rows)}**"
            + (f"; {len(on_base)} of the {since} changes are already on the base." if since else "."),
            "",
            "<details><summary>Every template, compared with the release</summary>",
            "",
        ]
        lines += table(rows, mark=lambda r: "already on the base" if r["base"]["result"] == "same" else "also since the base")
        lines += ["", "</details>"]
    else:
        lines += [f"**{summary(rows)}.**", ""]
        lines += table(rows)
    errors = [r for r in rows if r.get("errors") and (r["result"] == "changed" or r.get("base", {}).get("result") == "changed")]
    if errors:
        lines += ["", "## Errors", ""]
        for r in errors:
            for what, err in r["errors"].items():
                lines.append(f"- {r['template']}, {what}: {cell(err, 200)}")
    drawn = [r for r in rows if r.get("rasterizer")]
    if drawn:
        lines += [
            "",
            "## Rasterizer diagnostics",
            "",
            "pdftoppm drew text of these PDFs in a fallback font, because the font is neither in "
            "the PDF nor on this machine: their pixels may hide glyph differences. See "
            "CONTRIBUTING.md (Fonts for pdftoppm) for a setup that has them.",
            "",
            "| Template | Side | Messages |",
            "|---|---|---|",
        ]
        for r in drawn:
            for side, messages in sorted(r["rasterizer"].items()):
                lines.append(f"| {r['template']} | {side} | {cell('; '.join(messages), 200)} |")
    failures = [r for r in rows if r["result"] == "error"]
    if failures:
        lines += ["", "## Failed templates", "", "These could not be compared (the traceback is in the job's log):", ""]
        for r in failures:
            lines.append(f"- {r['template']}: {cell(r['failure'], 300)}")
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--old", required=True, help="a ferroreport binary, or a release version such as 1.3.0")
    ap.add_argument("--new", default=str(ROOT / "target" / "release" / ("ferroreport.exe" if os.name == "nt" else "ferroreport")),
                    help="a ferroreport binary or release version (default: target/release/ferroreport)")
    ap.add_argument("--base", help="also compare with this binary or release: the build of the commit "
                                   "a pull request starts from, to show what the pull request changes")
    ap.add_argument("--base-name", help="what the report calls the base (default: --base as given), "
                                        "such as its commit")
    ap.add_argument("--xlsx", action="store_true", help="also compare the XLSX workbooks")
    ap.add_argument("--strict", action="store_true",
                    help="exit with 1 when anything changed (since the base, with --base)")
    ap.add_argument("--only", help="only the templates whose name contains this")
    ap.add_argument("--dpi", type=int, default=100)
    ap.add_argument("--out", default=str(ROOT / "target" / "compat"))
    ap.add_argument("-j", "--jobs", type=int, default=os.cpu_count() or 2)
    args = ap.parse_args()

    if shutil.which("pdftoppm") is None:
        sys.exit("compat: pdftoppm (poppler) is needed to compare the pages")
    cache = ROOT / "target" / "compat-releases"
    specs = {"old": args.old, "new": args.new}
    if args.base:
        specs["base"] = args.base
    binaries, labels = {}, {}
    for side, spec in specs.items():
        binary, label = resolve(spec, cache)
        binaries[side] = binary
        labels[side] = (args.base_name if side == "base" and args.base_name else label, version_of(binary))

    out_root = Path(args.out)
    if out_root.exists():
        shutil.rmtree(out_root)
    out_root.mkdir(parents=True)
    items = [t for t in templates() if not args.only or args.only in t[0]]
    with ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        rows = list(pool.map(lambda t: compare_or_fail(t, binaries, out_root, args.dpi, args.xlsx), items))

    status = {"same": "SAME   ", "changed": "CHANGED", "fails in both": "FAILS  ", "error": "ERROR  "}
    for r in rows:
        if r["result"] == "error":
            print(f"{status['error']}  {r['template']:<40} {r['failure']}")
            continue
        c = r["base"] if args.base else r
        detail = ", ".join(c["changes"]) or (next(iter(r["errors"].values())) if r.get("errors") else "")
        since_old = f"  (since {labels['old'][0]}: {r['result']})" if args.base else ""
        print(f"{status[c['result']]}  {r['template']:<40} {detail}{since_old}")
    (out_root / "results.json").write_text(json.dumps(rows, indent=2, ensure_ascii=False) + "\n")
    (out_root / "report.md").write_text(markdown(rows, labels, args.xlsx), encoding="utf-8")
    old = counts(rows)
    line = f"\n{len(rows)} templates, {old['changed']} changed since {labels['old'][1]}"
    if args.base:
        line += f", {counts(rows, 'base')['changed']} since the base ({labels['base'][0]})"
    if old["error"]:
        line += f", {old['error']} could not be compared"
    print(f"{line}: {out_root / 'report.md'}")
    if old["error"]:
        return 1
    changed = counts(rows, "base" if args.base else None)["changed"]
    return 1 if args.strict and changed else 0


if __name__ == "__main__":
    sys.exit(main())
