//! `ferroreport migrate` over the fixtures: every template loads, and a report is written.

use std::process::Command;

#[test]
fn migrate_checks_and_converts_a_folder_of_templates() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = std::env::temp_dir().join(format!("ferroreport-migrate-{}", std::process::id()));
    let report = out.join("report.json");
    std::fs::create_dir_all(&out).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_ferroreport"))
        .current_dir(&root)
        .args(["migrate", "fixtures", "--report"])
        .arg(&report)
        .args(["--to", "ferro", "--out"])
        .arg(out.join("converted"))
        .output()
        .unwrap();
    assert!(status.status.success(), "{}", String::from_utf8_lossy(&status.stderr));
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    assert_eq!(json["failed"], 0);
    let results = json["results"].as_array().unwrap();
    assert!(results.len() >= 40);
    for r in results {
        let converted = r["converted"].as_str().expect("every template is converted");
        assert!(std::fs::read_to_string(converted).unwrap().starts_with("report "), "{converted}");
    }
    std::fs::remove_dir_all(&out).ok();
}

#[test]
fn migrate_jrxml_reports_unsupported_import_without_writing_output() {
    let dir = portable_templates("unsupported-import", &[]);
    let templates = dir.join("templates");
    let out_dir = dir.join("converted");
    let report = dir.join("report.json");
    std::fs::write(templates.join("a.ferro"), "report a page=100x100 margins=0\n  import \"common.styles\"\n").unwrap();
    std::fs::write(
        templates.join("b.ferro"),
        "report b page=100x100 margins=0\n  import \"supported.ferro\"\n  import : java.util.List\n",
    )
    .unwrap();
    std::fs::write(dir.join("supported.ferro"), "styles\n  style imported size=10\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_ferroreport"))
        .arg("migrate")
        .arg(&templates)
        .args(["--to", "jrxml", "--out"])
        .arg(&out_dir)
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
    let results = json["results"].as_array().unwrap();
    let rejected = results.iter().find(|r| r["path"].as_str().unwrap().ends_with("a.ferro")).unwrap();
    assert_eq!(rejected["loads"], false, "{rejected}");
    let error = rejected["error"].as_str().unwrap();
    assert!(error.contains("unsupported template import") && error.contains("common.styles"), "{error}");
    assert!(rejected["converted"].is_null(), "{rejected}");
    assert!(!out_dir.join("a.jrxml").exists());
    let valid = std::fs::read_to_string(out_dir.join("b.jrxml")).unwrap();
    assert!(valid.contains("name=\"imported\""), "{valid}");
    assert!(valid.contains("<import><![CDATA[java.util.List]]></import>"), "{valid}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn migrate_jasper_reports_unsupported_import_and_checks_the_other_templates() {
    let dir = portable_templates("unsupported-import-jasper", &["b"]);
    std::fs::write(dir.join("templates/a.ferro"), "report a page=100x100 margins=0\n  import \"common.styles\"\n").unwrap();
    let java = portable_fake_java(&dir);
    let (output, json) = portable_migrate_with(&dir, &java, &["--strict"], true);
    assert_eq!(output.status.code(), Some(1), "{json}");
    assert_eq!(json["failed"], 1);
    let rows = json["results"].as_array().unwrap();
    let a = rows.iter().find(|r| r["path"].as_str().unwrap().ends_with("a.ferro")).unwrap();
    let b = rows.iter().find(|r| r["path"].as_str().unwrap().ends_with("b.jrxml")).unwrap();
    let error = a["error"].as_str().unwrap();
    assert!(error.contains("unsupported template import") && error.contains("common.styles"), "{error}");
    assert!(a["jasper"].is_null(), "{a}");
    assert_eq!(b["jasper"]["same"], true, "{b}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A stand-in for `java` on the PATH: writes the arguments it was started with to `args` next to
/// itself, one per line, and the jobs it is given to `jobs`, and answers the jobs MigrateCheck is given (an empty CSV and no pages,
/// as JasperReports gives for a template with no bands and no rows), or only the first one
/// before crashing, as a JVM that runs out of memory partway through does.
#[cfg(unix)]
fn fake_java(dir: &std::path::Path, crash_after_first: bool) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let body = if crash_after_first {
        "IFS= read -r line\nanswer \"$line\"\necho 'Exception in thread \"main\" java.lang.OutOfMemoryError: Java heap space' >&2\nexit 1\n"
    } else {
        "while IFS= read -r line; do answer \"$line\"; done\n"
    };
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"\nanswer() {{\n  printf '%s\\n' \"$1\" >> \"$(dirname \"$0\")/jobs\"\n  id=$(printf '%s' \"$1\" | cut -f1)\n  stem=$(printf '%s' \"$1\" | cut -f5)\n  : > \"$stem.csv\"\n  printf '%s\\tok\\t0\\t1\\t1\\tok\\n' \"$id\"\n}}\n{body}"
    );
    let java = bin.join("java");
    std::fs::write(&java, script).unwrap();
    std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

#[cfg(unix)]
fn migrate_with(dir: &std::path::Path, java: &std::path::Path, extra: &[&str]) -> (std::process::Output, serde_json::Value) {
    let report = dir.join("report.json");
    let path = format!("{}:{}", java.display(), std::env::var("PATH").unwrap_or_default());
    let output = Command::new(env!("CARGO_BIN_EXE_ferroreport"))
        .env("PATH", path)
        .arg("migrate")
        .arg(dir.join("templates"))
        .args(["--jasper"])
        .arg(dir.join("lib"))
        .arg("--report")
        .arg(&report)
        .args(extra)
        .output()
        .unwrap();
    let json = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    (output, json)
}

#[cfg(unix)]
fn empty_templates(name: &str, names: &[&str]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ferroreport-migrate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("templates")).unwrap();
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    for n in names {
        std::fs::write(
            dir.join("templates").join(format!("{n}.jrxml")),
            format!(r#"<jasperReport name="{n}" pageWidth="100" pageHeight="100" columnWidth="100" leftMargin="0" rightMargin="0" topMargin="0" bottomMargin="0"/>"#),
        )
        .unwrap();
    }
    dir
}

/// Templates JasperReports answered for come out the same and pass --strict.
#[cfg(unix)]
#[test]
fn migrate_jasper_strict_passes_when_every_template_is_compared() {
    let dir = empty_templates("all", &["a", "b"]);
    let java = fake_java(&dir, false);
    let (out, json) = migrate_with(&dir, &java, &["--strict"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        stdout.contains("compared with JasperReports: 2 the same pages and text, 0 differ, 0 JasperReports could not render;"),
        "{stdout}"
    );
    assert_eq!(json["notCompared"], 0);
    for r in json["results"].as_array().unwrap() {
        assert!(r["jasperNotCompared"].is_null() && r["jasper"]["same"] == true, "{r}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// Java is started in UTC and en_US, whatever the machine's zone and language: expressions such
/// as new SimpleDateFormat("MMMM") or String.format("%.2f", ...) follow the runtime's own (#84).
#[cfg(unix)]
#[test]
fn migrate_jasper_starts_java_in_utc_and_en_us() {
    let dir = empty_templates("locale", &["a"]);
    let java = fake_java(&dir, false);
    let (out, _) = migrate_with(&dir, &java, &[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let args = std::fs::read_to_string(java.join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let classpath = args.iter().position(|a| *a == "-cp").expect("a classpath");
    for flag in ["-Djava.awt.headless=true", "-Duser.timezone=UTC", "-Duser.language=en", "-Duser.country=US"] {
        // JVM options only count before the program to run.
        let at = args.iter().position(|a| *a == flag).unwrap_or_else(|| panic!("{flag} in {args:?}"));
        assert!(at < classpath, "{flag} after -cp in {args:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// Java crashing after the first template: the others are not compared, and --strict says so.
#[cfg(unix)]
#[test]
fn migrate_jasper_strict_fails_when_java_stops_partway() {
    let dir = empty_templates("crash", &["a", "b", "c"]);
    let java = fake_java(&dir, true);
    let (out, json) = migrate_with(&dir, &java, &["--strict"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stdout}\n{stderr}");
    assert!(stdout.contains("0 JasperReports could not render, 2 not compared;"), "{stdout}");
    assert!(stdout.contains("not compared with JasperReports: JasperReports stopped before it (java exited with code 1: Exception in thread \"main\" java.lang.OutOfMemoryError"), "{stdout}");
    assert!(stderr.contains("2 were not compared with JasperReports"), "{stderr}");
    for name in ["b.jrxml", "c.jrxml"] {
        assert!(stderr.lines().any(|l| l.contains(name) && l.contains("JasperReports stopped before it")), "{stderr}");
    }
    assert!(!stderr.lines().any(|l| l.contains("a.jrxml")), "{stderr}");
    assert_eq!(json["notCompared"], 2);
    let results = json["results"].as_array().unwrap();
    assert!(results[0]["jasperNotCompared"].is_null() && results[0]["jasper"]["same"] == true);
    for r in &results[1..] {
        assert!(r["jasper"].is_null(), "{r}");
        assert!(r["jasperNotCompared"].as_str().unwrap().starts_with("JasperReports stopped before it"), "{r}");
    }
    // --strict-pixels alone fails on them too; without either, the run passes and says so.
    let (out, _) = migrate_with(&dir, &java, &["--strict-pixels"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("--strict-pixels: 2 template(s) were not compared with JasperReports"), "{stderr}");
    let report = dir.join("report.md");
    let out = Command::new(env!("CARGO_BIN_EXE_ferroreport"))
        .env("PATH", format!("{}:{}", java.display(), std::env::var("PATH").unwrap_or_default()))
        .arg("migrate")
        .arg(dir.join("templates"))
        .arg("--jasper")
        .arg(dir.join("lib"))
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let md = std::fs::read_to_string(&report).unwrap();
    assert!(md.contains("**2** template(s) were not compared with JasperReports"), "{md}");
    assert!(md.contains("not compared with JasperReports: JasperReports stopped before it"), "{md}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn migrate_resolves_parent_resources_for_templates_in_the_working_directory() {
    let root = std::env::temp_dir().join(format!("ferroreport-migrate-cwd-{}", std::process::id()));
    let templates = root.join("templates");
    let shared = root.join("shared");
    std::fs::create_dir_all(&templates).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(root.join("common.ferro"), "styles\n  style parent_style size=14\n").unwrap();
    std::fs::write(shared.join("common.ferro"), "styles\n  style extra_style size=10\n").unwrap();
    std::fs::write(templates.join("report.ferro"), "report \"report\" page=100x100 margins=0\n  import \"common.ferro\"\n")
        .unwrap();

    for (cwd, template) in [(&root, "./templates/report.ferro"), (&templates, "report.ferro"), (&templates, "./report.ferro")] {
        let out_dir = cwd.join("converted");
        let output = Command::new(env!("CARGO_BIN_EXE_ferroreport"))
            .current_dir(cwd)
            .args(["migrate", template, "--strict", "--resources"])
            .arg(&shared)
            .args(["--to", "jrxml", "--out"])
            .arg(&out_dir)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{template}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let jrxml = std::fs::read_to_string(out_dir.join(template).with_extension("jrxml")).unwrap();
        assert!(jrxml.contains("name=\"parent_style\""), "{template}: {jrxml}");
        assert!(!jrxml.contains("name=\"extra_style\""), "{template}: {jrxml}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// A .ferro template whose import is in a --resources folder, and one whose import is in its
/// parent folder: written as JRXML for JasperReports from the same folders the check and
/// ferroreport's render read, they are compared, and JasperReports is given those folders too, in
/// the same order (#157).
#[cfg(unix)]
#[test]
fn migrate_jasper_reads_resources_from_the_same_folders_as_the_check() {
    let dir = empty_templates("ferro", &[]);
    let templates = dir.join("templates");
    let shared = dir.join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("parts.ferro"), "styles\n  style plain size=10\n").unwrap();
    std::fs::write(templates.join("b.ferro"), "report \"b\" page=100x100 margins=0\n  import \"parts.ferro\"\n").unwrap();
    // In the parent of the templates' folder (outside the folder migrated).
    std::fs::write(dir.join("common.ferro"), "styles\n  style big size=14\n").unwrap();
    std::fs::write(templates.join("c.ferro"), "report \"c\" page=100x100 margins=0\n  import \"common.ferro\"\n").unwrap();
    let java = fake_java(&dir, false);
    let out_dir = dir.join("converted");
    let (out, json) = migrate_with(
        &dir,
        &java,
        &["--strict", "--resources", shared.to_str().unwrap(), "--to", "jrxml", "--out", out_dir.to_str().unwrap()],
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}\n{stderr}");
    assert_eq!(json["notCompared"], 0, "{json}");
    for name in ["b.ferro", "c.ferro"] {
        let r = json["results"].as_array().unwrap().iter().find(|r| r["path"].as_str().unwrap().ends_with(name)).unwrap();
        assert_eq!(r["loads"], true, "{r}");
        assert!(r["jasperNotCompared"].is_null() && r["jasper"]["same"] == true, "{r}");
    }
    // The conversion read the imports from the same folders.
    assert!(std::fs::read_to_string(out_dir.join("b.jrxml")).unwrap().contains("name=\"plain\""));
    assert!(std::fs::read_to_string(out_dir.join("c.jrxml")).unwrap().contains("name=\"big\""));
    // JasperReports looks in the template's folder, its parent and --resources, in that order.
    let jobs = std::fs::read_to_string(java.join("jobs")).unwrap();
    assert_eq!(jobs.lines().count(), 2, "{jobs}");
    let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
    for line in jobs.lines() {
        let folders: Vec<&str> = line.split('\t').skip(5).collect();
        assert_eq!(folders, [path(&templates), path(&dir), path(&shared)], "{line}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A .ferro template whose import is in none of the folders, or outside them (`..`), is not
/// written as JRXML for JasperReports: --strict says it was not compared.
#[cfg(unix)]
#[test]
fn migrate_jasper_does_not_read_imports_outside_the_resource_folders() {
    let dir = empty_templates("ferro-outside", &["a"]);
    let templates = dir.join("templates");
    std::fs::create_dir_all(templates.join("sub")).unwrap();
    // Readable through `..` from the parent folder, but the check refuses it, and so does the conversion.
    std::fs::write(dir.join("secret.ferro"), "styles\n  style plain size=10\n").unwrap();
    std::fs::write(templates.join("sub/b.ferro"), "report \"b\" page=100x100 margins=0\n  import \"../secret.ferro\"\n").unwrap();
    let java = fake_java(&dir, false);
    let out_dir = dir.join("converted");
    let (out, json) = migrate_with(&dir, &java, &["--strict", "--to", "jrxml", "--out", out_dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    let b = json["results"].as_array().unwrap().iter().find(|r| r["path"].as_str().unwrap().ends_with("b.ferro")).unwrap();
    assert_eq!(b["loads"], false, "{b}");
    assert!(b["jasper"].is_null(), "{b}");
    assert!(!out_dir.join("sub/b.jrxml").exists());
    std::fs::remove_dir_all(&dir).ok();
}

// A native stand-in avoids shell and batch-file differences on Windows and Linux.
fn portable_fake_java(dir: &std::path::Path) -> std::path::PathBuf {
    const SOURCE: &str = r#"use std::io::{self, BufRead};
fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split('\t').collect();
        let stem = fields[4];
        if fields[1].contains("jasper-fails") {
            println!("{}\terror\t0\t0\t0\tJasper render failed", fields[0]);
            continue;
        }
        std::fs::write(format!("{stem}.pdf"), []).unwrap();
        if std::env::var_os("FERROREPORT_TEST_WRITE_CSV").is_some() || fields[0] != "0" {
            std::fs::write(format!("{stem}.csv"), []).unwrap();
        }
        println!("{}\tok\t0\t1\t1\tok", fields[0]);
    }
}
"#;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let source = bin.join("fake_java.rs");
    std::fs::write(&source, SOURCE).unwrap();
    let output = Command::new("rustc")
        .arg(&source)
        .arg("-o")
        .arg(bin.join(format!("java{}", std::env::consts::EXE_SUFFIX)))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    bin
}

/// A Jasper render failure must not produce spurious --keep copy errors.
#[test]
fn migrate_keep_jasper_render_failure_has_no_copy_warnings() {
    let dir = portable_templates("keep-render-failure", &["jasper-fails"]);
    let java = portable_fake_java(&dir);
    let keep = dir.join("keep");
    let (out, json) = portable_migrate_with(&dir, &java, &["--keep", keep.to_str().unwrap(), "--strict"], true);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains("could not copy"), "{stdout}");
    assert_eq!(json["partial"], 0);
    assert_eq!(json["results"][0]["unsupported"], serde_json::json!([]));
    assert_eq!(json["results"][0]["keepErrors"], serde_json::json!([]));
    assert_eq!(json["results"][0]["jasper"]["jasperError"], "Jasper render failed");
    assert!(keep.join("jasper-fails.ferroreport.csv").is_file());
    assert!(!keep.join("jasper-fails.jasper.csv").exists());
    std::fs::remove_dir_all(&dir).ok();
}

/// A missing Jasper CSV must leave the other template compared normally (#158).
#[test]
fn migrate_jasper_missing_csv_does_not_stop_the_folder() {
    let dir = portable_templates("missing-csv-folder", &["a", "b"]);
    let java = portable_fake_java(&dir);
    let (out, json) = portable_migrate_with(&dir, &java, &["--strict"], false);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json["notCompared"], 1);
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(results[0]["jasper"].is_null());
    assert!(results[0]["jasperNotCompared"].as_str().unwrap().starts_with("JasperReports wrote no CSV ("));
    assert_eq!(results[1]["jasper"]["same"], true);
    assert!(results[1]["jasperNotCompared"].is_null());
    std::fs::remove_dir_all(&dir).ok();
}

/// A blocked --keep parent is reported separately from unsupported features.
#[test]
fn migrate_keep_directory_failure_is_reported() {
    let dir = portable_templates("keep-directory", &["a"]);
    let java = portable_fake_java(&dir);
    let keep = dir.join("keep");
    std::fs::write(&keep, []).unwrap();
    let (out, json) = portable_migrate_with(&dir, &java, &["--keep", keep.to_str().unwrap(), "--strict"], true);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json["partial"], 0);
    let errors = json["results"][0]["keepErrors"].as_array().unwrap();
    assert!(errors.iter().any(|e| e.as_str().unwrap().contains("could not create directory")), "{errors:?}");
    std::fs::remove_dir_all(&dir).ok();
}

fn portable_templates(name: &str, names: &[&str]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ferroreport-migrate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("templates")).unwrap();
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    for name in names {
        std::fs::write(
            dir.join("templates").join(format!("{name}.jrxml")),
            format!(r#"<jasperReport name="{name}" pageWidth="100" pageHeight="100" columnWidth="100" leftMargin="0" rightMargin="0" topMargin="0" bottomMargin="0"/>"#),
        )
        .unwrap();
    }
    dir
}

fn portable_migrate_with(
    dir: &std::path::Path,
    java: &std::path::Path,
    extra: &[&str],
    write_csv: bool,
) -> (std::process::Output, serde_json::Value) {
    const WRITE_CSV_ENV: &str = "FERROREPORT_TEST_WRITE_CSV";
    let report = dir.join("report.json");
    let mut paths = vec![java.to_path_buf()];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferroreport"));
    command.env_remove(WRITE_CSV_ENV);
    if write_csv {
        command.env(WRITE_CSV_ENV, "1");
    }
    let output = command
        .env("PATH", std::env::join_paths(paths).unwrap())
        .arg("migrate")
        .arg(dir.join("templates"))
        .arg("--jasper")
        .arg(dir.join("lib"))
        .arg("--report")
        .arg(&report)
        .args(extra)
        .output()
        .unwrap();
    let json = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    (output, json)
}

/// An OK answer without a CSV must not be compared as empty text (#158).
#[test]
fn migrate_jasper_missing_csv_is_not_compared() {
    let dir = portable_templates("missing-csv", &["a"]);
    let java = portable_fake_java(&dir);
    for extra in [&[][..], &["--strict"][..]] {
        let (out, json) = portable_migrate_with(&dir, &java, extra, false);
        assert_eq!(out.status.success(), extra.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(json["notCompared"], 1);
        let result = &json["results"][0];
        assert!(result["jasper"].is_null(), "{result}");
        assert!(result["jasperNotCompared"].as_str().unwrap().starts_with("JasperReports wrote no CSV ("), "{result}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("not compared with JasperReports: JasperReports wrote no CSV ("));
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// An invalid UTF-8 .ferro file must not stop comparison of the other templates (#159).
/// The check already rejects it, so `compare_with_jasper` skips it; the read there only fails
/// when the file changes after the check, which a test can't stage. This guards the outcome.
#[test]
fn migrate_jasper_unreadable_ferro_does_not_stop_the_folder() {
    const INVALID_UTF8: &[u8] = b"\xff\xfe\x00bad";
    let dir = portable_templates("unreadable-ferro", &["a", "c"]);
    let file = dir.join("templates/b.ferro");
    std::fs::write(&file, INVALID_UTF8).unwrap();
    let read_error = std::fs::read_to_string(&file).unwrap_err().to_string();
    let java = portable_fake_java(&dir);
    let (out, json) = portable_migrate_with(&dir, &java, &["--strict"], true);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(json["notCompared"], 0);
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["jasper"]["same"], true);
    assert_eq!(results[2]["jasper"]["same"], true);
    let b = &results[1];
    assert_eq!(b["loads"], false, "{b}");
    assert!(b["jasper"].is_null(), "{b}");
    assert!(b["path"].as_str().unwrap().ends_with("b.ferro"), "{b}");
    assert_eq!(b["error"], read_error, "{b}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Every failed --keep copy is warned about, and --strict fails on it (#160).
#[test]
fn migrate_keep_warns_for_each_failed_copy_and_fails_strict() {
    let dir = portable_templates("keep-copy", &["a"]);
    let java = portable_fake_java(&dir);
    let keep = dir.join("keep");
    const SUFFIXES: [&str; 4] = ["jasper.pdf", "ferroreport.pdf", "jasper.csv", "ferroreport.csv"];
    // A directory at each destination deterministically rejects copies, including as root.
    for suffix in SUFFIXES {
        std::fs::create_dir_all(keep.join(format!("a.{suffix}"))).unwrap();
    }
    for strict in [false, true] {
        let mut extra = vec!["--keep", keep.to_str().unwrap()];
        if strict {
            extra.push("--strict");
        }
        let (out, json) = portable_migrate_with(&dir, &java, &extra, true);
        assert_eq!(out.status.success(), !strict, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(json["partial"], 0);
        assert_eq!(json["supported"], 1);
        assert_eq!(json["results"][0]["unsupported"], serde_json::json!([]));
        if strict {
            assert!(String::from_utf8_lossy(&out.stderr).contains("4 --keep error(s)"));
        }
        let warnings = json["results"][0]["keepErrors"].as_array().unwrap();
        assert_eq!(warnings.len(), SUFFIXES.len());
        for suffix in SUFFIXES {
            let path = keep.join(format!("a.{suffix}"));
            assert!(
                warnings.iter().any(|w| {
                    let w = w.as_str().unwrap();
                    w.contains("could not copy") && w.contains(path.to_str().unwrap()) && w.contains(": ")
                }),
                "{warnings:?}"
            );
            assert!(String::from_utf8_lossy(&out.stdout).contains(path.to_str().unwrap()));
        }
    }
    let report = dir.join("report.md");
    let (out, _) =
        portable_migrate_with(&dir, &java, &["--keep", keep.to_str().unwrap(), "--report", report.to_str().unwrap()], true);
    assert!(out.status.success());
    let markdown = std::fs::read_to_string(report).unwrap();
    assert!(markdown.contains("**0** use features not supported yet"), "{markdown}");
    for suffix in SUFFIXES {
        assert!(markdown.contains(&format!("a.{suffix}")), "{markdown}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
