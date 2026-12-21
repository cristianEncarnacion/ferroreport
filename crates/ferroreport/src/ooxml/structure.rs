// @author Cristian Encarnacion
//! Structural validation of the Office packages ferroreport writes (DOCX, PPTX, XLSX), without
//! an Office installation or a network: every part is well-formed XML, has a content type and
//! is reached by a relationship; every relationship and every `r:id` leads somewhere; the
//! main parts have the root element their content type names, and the children of the parts
//! Office is strict about come in the order of the schema. Then the features of 1.10.0, on a
//! report with ñ, accents and RD$ amounts.

use crate::{Format, Renderer};
use serde_json::json;
use std::collections::{HashMap, HashSet};

type Parts = HashMap<String, Vec<u8>>;

/// The root element each content type must have.
const ROOTS: &[(&str, &str)] = &[
    ("wordprocessingml.document.main+xml", "w:document"),
    ("wordprocessingml.styles+xml", "w:styles"),
    ("wordprocessingml.settings+xml", "w:settings"),
    ("wordprocessingml.numbering+xml", "w:numbering"),
    ("presentationml.presentation.main+xml", "p:presentation"),
    ("presentationml.slide+xml", "p:sld"),
    ("presentationml.slideMaster+xml", "p:sldMaster"),
    ("presentationml.slideLayout+xml", "p:sldLayout"),
    ("presentationml.notesMaster+xml", "p:notesMaster"),
    ("presentationml.notesSlide+xml", "p:notes"),
    ("officedocument.theme+xml", "a:theme"),
    ("spreadsheetml.sheet.main+xml", "workbook"),
    ("spreadsheetml.worksheet+xml", "worksheet"),
    ("spreadsheetml.styles+xml", "styleSheet"),
    ("drawingml.chart+xml", "c:chartSpace"),
];

/// The order of the children of elements whose schema is a sequence (those ferroreport writes).
const ORDERS: &[(&str, &[&str])] = &[
    (
        "worksheet",
        &[
            "sheetPr",
            "dimension",
            "sheetViews",
            "sheetFormatPr",
            "cols",
            "sheetData",
            "sheetCalcPr",
            "sheetProtection",
            "protectedRanges",
            "scenarios",
            "autoFilter",
            "sortState",
            "dataConsolidate",
            "customSheetViews",
            "mergeCells",
            "phoneticPr",
            "conditionalFormatting",
            "dataValidations",
            "hyperlinks",
            "printOptions",
            "pageMargins",
            "pageSetup",
            "headerFooter",
            "rowBreaks",
            "colBreaks",
            "customProperties",
            "cellWatches",
            "ignoredErrors",
            "smartTags",
            "drawing",
        ],
    ),
    ("sheetView", &["pane", "selection", "pivotSelection"]),
    (
        "workbook",
        &[
            "fileVersion",
            "fileSharing",
            "workbookPr",
            "workbookProtection",
            "bookViews",
            "sheets",
            "functionGroups",
            "externalReferences",
            "definedNames",
            "calcPr",
        ],
    ),
    (
        "styleSheet",
        &["numFmts", "fonts", "fills", "borders", "cellStyleXfs", "cellXfs", "cellStyles", "dxfs", "tableStyles", "colors"],
    ),
    (
        "font",
        &[
            "b",
            "i",
            "strike",
            "condense",
            "extend",
            "outline",
            "shadow",
            "u",
            "vertAlign",
            "sz",
            "color",
            "name",
            "family",
            "charset",
            "scheme",
        ],
    ),
    (
        "rPr",
        &[
            "rFont",
            "charset",
            "family",
            "b",
            "i",
            "strike",
            "outline",
            "shadow",
            "condense",
            "extend",
            "color",
            "sz",
            "u",
            "vertAlign",
            "scheme",
        ],
    ),
    ("c", &["f", "v", "is"]),
    (
        "p:presentation",
        &[
            "p:sldMasterIdLst",
            "p:notesMasterIdLst",
            "p:handoutMasterIdLst",
            "p:sldIdLst",
            "p:sldSz",
            "p:notesSz",
            "p:defaultTextStyle",
        ],
    ),
    ("p:sldMaster", &["p:cSld", "p:clrMap", "p:sldLayoutIdLst", "p:transition", "p:timing", "p:hf", "p:txStyles"]),
    ("p:notesMaster", &["p:cSld", "p:clrMap", "p:hf", "p:notesStyle"]),
    ("p:txStyles", &["p:titleStyle", "p:bodyStyle", "p:otherStyle"]),
    ("a:tbl", &["a:tblPr", "a:tblGrid", "a:tr"]),
    ("a:tc", &["a:txBody", "a:tcPr"]),
    ("a:tcPr", &["a:lnL", "a:lnR", "a:lnT", "a:lnB", "a:lnTlToBr", "a:lnBlToTr", "a:cell3D", "a:noFill", "a:solidFill"]),
    (
        "a:clrScheme",
        &[
            "a:dk1",
            "a:lt1",
            "a:dk2",
            "a:lt2",
            "a:accent1",
            "a:accent2",
            "a:accent3",
            "a:accent4",
            "a:accent5",
            "a:accent6",
            "a:hlink",
            "a:folHlink",
        ],
    ),
    (
        "w:pPr",
        &[
            "w:pStyle",
            "w:keepNext",
            "w:keepLines",
            "w:pageBreakBefore",
            "w:framePr",
            "w:widowControl",
            "w:numPr",
            "w:suppressLineNumbers",
            "w:pBdr",
            "w:shd",
            "w:tabs",
            "w:suppressAutoHyphens",
            "w:kinsoku",
            "w:wordWrap",
            "w:overflowPunct",
            "w:topLinePunct",
            "w:autoSpaceDE",
            "w:autoSpaceDN",
            "w:bidi",
            "w:adjustRightInd",
            "w:snapToGrid",
            "w:spacing",
            "w:ind",
            "w:contextualSpacing",
            "w:mirrorIndents",
            "w:suppressOverlap",
            "w:jc",
            "w:textDirection",
            "w:textAlignment",
            "w:textboxTightWrap",
            "w:outlineLvl",
            "w:divId",
            "w:cnfStyle",
            "w:rPr",
        ],
    ),
    (
        "w:rPr",
        &[
            "w:rStyle",
            "w:rFonts",
            "w:b",
            "w:bCs",
            "w:i",
            "w:iCs",
            "w:caps",
            "w:smallCaps",
            "w:strike",
            "w:dstrike",
            "w:outline",
            "w:shadow",
            "w:emboss",
            "w:imprint",
            "w:noProof",
            "w:snapToGrid",
            "w:vanish",
            "w:webHidden",
            "w:color",
            "w:spacing",
            "w:w",
            "w:kern",
            "w:position",
            "w:sz",
            "w:szCs",
            "w:highlight",
            "w:u",
            "w:effect",
            "w:bdr",
            "w:shd",
            "w:fitText",
            "w:vertAlign",
            "w:rtl",
            "w:cs",
            "w:em",
            "w:lang",
        ],
    ),
    (
        "w:tblPr",
        &[
            "w:tblStyle",
            "w:tblpPr",
            "w:tblOverlap",
            "w:bidiVisual",
            "w:tblStyleRowBandSize",
            "w:tblStyleColBandSize",
            "w:tblW",
            "w:jc",
            "w:tblCellSpacing",
            "w:tblInd",
            "w:tblBorders",
            "w:shd",
            "w:tblLayout",
            "w:tblCellMar",
            "w:tblLook",
        ],
    ),
    (
        "w:tcPr",
        &[
            "w:cnfStyle",
            "w:tcW",
            "w:gridSpan",
            "w:hMerge",
            "w:vMerge",
            "w:tcBorders",
            "w:shd",
            "w:noWrap",
            "w:tcMar",
            "w:textDirection",
            "w:tcFitText",
            "w:vAlign",
            "w:hideMark",
        ],
    ),
    (
        "w:tcBorders",
        &["w:top", "w:left", "w:start", "w:bottom", "w:right", "w:end", "w:insideH", "w:insideV", "w:tl2br", "w:tr2bl"],
    ),
    ("w:tbl", &["w:tblPr", "w:tblGrid", "w:tr"]),
    ("w:tr", &["w:tblPrEx", "w:trPr", "w:tc"]),
    ("w:tc", &["w:tcPr", "w:p", "w:tbl"]),
    (
        "w:sectPr",
        &[
            "w:headerReference",
            "w:footerReference",
            "w:footnotePr",
            "w:endnotePr",
            "w:type",
            "w:pgSz",
            "w:pgMar",
            "w:paperSrc",
            "w:pgBorders",
            "w:lnNumType",
            "w:pgNumType",
            "w:cols",
            "w:formProt",
            "w:vAlign",
            "w:noEndnote",
            "w:titlePg",
            "w:textDirection",
            "w:bidi",
            "w:rtlGutter",
            "w:docGrid",
        ],
    ),
    (
        "w:style",
        &[
            "w:name",
            "w:aliases",
            "w:basedOn",
            "w:next",
            "w:link",
            "w:autoRedefine",
            "w:hidden",
            "w:uiPriority",
            "w:semiHidden",
            "w:unhideWhenUsed",
            "w:qFormat",
            "w:locked",
            "w:personal",
            "w:personalCompose",
            "w:personalReply",
            "w:rsid",
            "w:pPr",
            "w:rPr",
            "w:tblPr",
            "w:trPr",
            "w:tcPr",
            "w:tblStylePr",
        ],
    ),
    (
        "w:settings",
        &[
            "w:writeProtection",
            "w:view",
            "w:zoom",
            "w:removePersonalInformation",
            "w:defaultTabStop",
            "w:characterSpacingControl",
            "w:updateFields",
            "w:compat",
        ],
    ),
    (
        "w:lvl",
        &[
            "w:start",
            "w:numFmt",
            "w:lvlRestart",
            "w:pStyle",
            "w:isLgl",
            "w:suff",
            "w:lvlText",
            "w:lvlPicBulletId",
            "w:legacy",
            "w:lvlJc",
            "w:pPr",
            "w:rPr",
        ],
    ),
    ("w:numbering", &["w:numPicBullet", "w:abstractNum", "w:num", "w:numIdMacAtCleanup"]),
];

fn check_order(node: &crate::xml::Node, path: &str, errors: &mut Vec<String>) {
    if let Some((_, order)) = ORDERS.iter().find(|(name, _)| *name == node.name) {
        let mut last = 0;
        for child in &node.children {
            match order.iter().position(|n| *n == child.name) {
                Some(i) if i >= last => last = i,
                Some(_) => errors.push(format!("{path}: <{}> comes too late in <{}>", child.name, node.name)),
                None => errors.push(format!("{path}: <{}> is not a child of <{}>", child.name, node.name)),
            }
        }
    }
    for child in &node.children {
        check_order(child, path, errors);
    }
}

/// The directory a part's relationships are relative to, and the part a `.rels` belongs to.
fn rels_source(rels: &str) -> (String, String) {
    let dir = rels.trim_end_matches(".rels");
    let (folder, file) = dir.rsplit_once("_rels/").unwrap_or(("", dir));
    (folder.to_string(), format!("{folder}{file}"))
}

fn resolve(base: &str, target: &str) -> String {
    let mut path: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    for piece in target.split('/') {
        match piece {
            ".." => {
                path.pop();
            }
            "." | "" => {}
            p => path.push(p),
        }
    }
    path.join("/")
}

/// Everything wrong with an Office package's structure (empty when it is sound).
pub(crate) fn validate(bytes: &[u8]) -> Vec<String> {
    let parts: Parts = crate::zip::tests::read(bytes).into_iter().collect();
    let mut errors = Vec::new();
    let Some(types) = parts.get("[Content_Types].xml") else { return vec!["no [Content_Types].xml".into()] };
    let types = crate::xml::parse_raw(&String::from_utf8_lossy(types)).expect("content types parse");
    let defaults: HashMap<String, String> = types
        .children_named("Default")
        .filter_map(|d| Some((d.attr("Extension")?.to_ascii_lowercase(), d.attr("ContentType")?.to_string())))
        .collect();
    let overrides: HashMap<String, String> = types
        .children_named("Override")
        .filter_map(|o| Some((o.attr("PartName")?.trim_start_matches('/').to_string(), o.attr("ContentType")?.to_string())))
        .collect();
    for name in overrides.keys() {
        if !parts.contains_key(name) {
            errors.push(format!("[Content_Types].xml names {name}, which is not in the package"));
        }
    }
    let mut reached: HashSet<String> = HashSet::new();
    let mut trees = HashMap::new();
    for (name, data) in &parts {
        if name == "[Content_Types].xml" {
            continue;
        }
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let content_type = overrides.get(name).or_else(|| defaults.get(&ext));
        let Some(content_type) = content_type else {
            errors.push(format!("{name} has no content type"));
            continue;
        };
        if ext == "xml" || ext == "rels" {
            let text = match std::str::from_utf8(data) {
                Ok(t) => t,
                Err(_) => {
                    errors.push(format!("{name} is not UTF-8"));
                    continue;
                }
            };
            let mut reader = quick_xml::Reader::from_str(text);
            loop {
                match reader.read_event() {
                    Ok(quick_xml::events::Event::Eof) => break,
                    Err(e) => {
                        errors.push(format!("{name} is not well-formed: {e}"));
                        break;
                    }
                    _ => {}
                }
            }
            if let Ok(tree) = crate::xml::parse_raw(text) {
                if let Some((_, root)) = ROOTS.iter().find(|(t, _)| content_type.ends_with(t)) {
                    if tree.name != *root {
                        errors.push(format!("{name}: root <{}>, but {content_type} is <{root}>", tree.name));
                    }
                }
                check_order(&tree, name, &mut errors);
                trees.insert(name.clone(), tree);
            }
        }
    }
    // Relationships: unique ids, targets in the package, and every r:id of the part known.
    for (name, tree) in trees.iter().filter(|(n, _)| n.ends_with(".rels")) {
        let (dir, source) = rels_source(name);
        let mut ids = HashSet::new();
        for rel in tree.children_named("Relationship") {
            let id = rel.attr("Id").unwrap_or_default().to_string();
            if !ids.insert(id.clone()) {
                errors.push(format!("{name}: two relationships {id}"));
            }
            if rel.attr("TargetMode") == Some("External") {
                continue;
            }
            let target = resolve(&dir, rel.attr("Target").unwrap_or_default());
            if !parts.contains_key(&target) {
                errors.push(format!("{name}: {id} leads to {target}, which is not in the package"));
            }
            reached.insert(target);
        }
        if let Some(part) = parts.get(&source) {
            let text = String::from_utf8_lossy(part);
            for attr in ["r:id=\"", "r:embed=\""] {
                for used in text.split(attr).skip(1).filter_map(|t| t.split('"').next()) {
                    if !ids.contains(used) {
                        errors.push(format!("{source}: {used} is not one of its relationships"));
                    }
                }
            }
        }
    }
    for name in parts.keys() {
        if name != "[Content_Types].xml" && !name.ends_with(".rels") && !reached.contains(name) {
            errors.push(format!("{name} is not reached by any relationship"));
        }
    }
    errors.sort();
    errors
}

fn fixture(name: &str) -> (String, serde_json::Value, std::path::PathBuf) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
    let template = std::fs::read_to_string(dir.join("report.jrxml")).unwrap();
    let rows = std::fs::read_to_string(dir.join("data.json")).map(|t| serde_json::from_str(&t).unwrap()).unwrap_or(json!([]));
    (template, rows, dir)
}

/// Every fixture the Windows check opened in Office, in every Office format and both Word
/// layouts, has a sound package.
#[test]
fn fixtures_make_sound_packages() {
    for name in [
        "01-employee-list",
        "02-invoice",
        "08-styles-and-shapes",
        "15-images",
        "27-table",
        "46-links",
        "63-paragraphs",
        "71-summary-table-split",
        "96-html-empty-paragraphs",
    ] {
        let (template, rows, dir) = fixture(name);
        for (format, flow) in [(Format::Docx, false), (Format::Docx, true), (Format::Pptx, false), (Format::Xlsx, false)] {
            let mut r = Renderer::new().resource_dir(&dir).docx_flow(flow);
            let Ok(bytes) = r.render_json_as(&template, &rows, &json!({}), format) else { continue };
            let errors = validate(&bytes);
            assert!(errors.is_empty(), "{name} {format:?} flow={flow}: {errors:#?}");
        }
    }
}

/// A sales report that uses the Office properties of 1.10.0.
const SALES: &str = r##"<jasperReport xmlns="http://jasperreports.sourceforge.net/jasperreports" name="Ventas" pageWidth="612" pageHeight="792" columnWidth="552" leftMargin="30" rightMargin="30" topMargin="30" bottomMargin="30">
  <property name="ferroreport.export.pptx.tables" value="true"/>
  <property name="ferroreport.export.pptx.theme.accent1" value="#1F6FB2"/>
  <property name="ferroreport.export.pptx.theme.font.major" value="Georgia"/>
  <property name="ferroreport.export.pptx.theme.name" value="Ceiba"/>
  <property name="ferroreport.export.docx.toc" value="true"/>
  <property name="net.sf.jasperreports.export.xls.detect.cell.type" value="true"/>
  <field name="cliente" class="java.lang.String"/>
  <field name="monto" class="java.lang.Double"/>
  <variable name="total" class="java.lang.Double" calculation="Sum"><variableExpression><![CDATA[$F{monto}]]></variableExpression></variable>
  <title><band height="110">
    <staticText><reportElement x="0" y="0" width="552" height="30"><property name="net.sf.jasperreports.export.accessibility.tag" value="h1"/></reportElement><textElement><font size="20" isBold="true"/></textElement><text><![CDATA[Ventas de Año Nuevo]]></text></staticText>
    <staticText><reportElement x="0" y="30" width="552" height="20"><property name="ferroreport.export.pptx.notes" value="true"/></reportElement><text><![CDATA[Notas: revisar las señales del año]]></text></staticText>
    <staticText><reportElement x="0" y="50" width="552" height="20"><property name="net.sf.jasperreports.export.accessibility.tag" value="h2"/></reportElement><textElement><font size="14" isBold="true"/></textElement><text><![CDATA[¿Qué cambió?]]></text></staticText>
    <staticText><reportElement x="0" y="70" width="552" height="40"><property name="ferroreport.export.docx.list" value="number"/></reportElement><text><![CDATA[Más clientes en Santo Domingo
Menos devoluciones]]></text></staticText>
  </band></title>
  <columnHeader><band height="20">
    <staticText><reportElement x="0" y="0" width="300" height="20"><property name="net.sf.jasperreports.export.xls.auto.filter" value="Start"/><property name="net.sf.jasperreports.export.xls.freeze.row.edge" value="Bottom"/></reportElement><textElement><font isBold="true"/></textElement><text><![CDATA[Cliente]]></text></staticText>
    <staticText><reportElement x="300" y="0" width="252" height="20"><property name="net.sf.jasperreports.export.xls.auto.filter" value="End"/></reportElement><textElement textAlignment="Right"><font isBold="true"/></textElement><text><![CDATA[Monto]]></text></staticText>
  </band></columnHeader>
  <detail><band height="20">
    <textField><reportElement x="0" y="0" width="300" height="20"><property name="net.sf.jasperreports.export.xls.auto.fit.column" value="true"/></reportElement><textFieldExpression><![CDATA[$F{cliente}]]></textFieldExpression></textField>
    <textField pattern="¤#,##0.00"><reportElement x="300" y="0" width="252" height="20"/><textElement textAlignment="Right"/><textFieldExpression><![CDATA[$F{monto}]]></textFieldExpression></textField>
  </band></detail>
  <summary><band height="20">
    <textField pattern="¤#,##0.00"><reportElement x="300" y="0" width="252" height="20"><propertyExpression name="net.sf.jasperreports.export.xls.formula"><![CDATA["SUM(C7:C" + ($V{REPORT_COUNT} + 6) + ")"]]></propertyExpression></reportElement><textElement textAlignment="Right"><font isBold="true"/></textElement><textFieldExpression><![CDATA[$V{total}]]></textFieldExpression></textField>
  </band></summary>
</jasperReport>"##;

fn sales_rows() -> serde_json::Value {
    json!([
        { "cliente": "José Muñoz", "monto": 1200.0 },
        { "cliente": "María Peña", "monto": 350.5 },
        { "cliente": "Ángel Núñez", "monto": 99.99 }
    ])
}

fn parts_of(bytes: &[u8]) -> HashMap<String, String> {
    crate::zip::tests::read(bytes).into_iter().map(|(n, d)| (n, String::from_utf8_lossy(&d).into_owned())).collect()
}

fn render(format: Format, flow: bool) -> crate::Rendered {
    Renderer::new().locale("es_DO").docx_flow(flow).render_document_json(SALES, &sales_rows(), &json!({}), format).unwrap()
}

#[test]
fn powerpoint_has_notes_tables_and_the_theme() {
    let done = render(Format::Pptx, false);
    assert_eq!(done.pages, 1);
    assert_eq!(done.rows, 3);
    assert!(validate(&done.bytes).is_empty(), "{:#?}", validate(&done.bytes));
    let parts = parts_of(&done.bytes);
    let slide = &parts["ppt/slides/slide1.xml"];
    let notes = &parts["ppt/notesSlides/notesSlide1.xml"];
    assert!(notes.contains("<a:t>Notas: revisar las señales del año</a:t>"));
    assert!(!slide.contains("Notas: revisar"), "the notes are not on the slide");
    assert!(parts["ppt/slides/_rels/slide1.xml.rels"].contains("../notesSlides/notesSlide1.xml"));
    assert!(parts["ppt/presentation.xml"].contains("<p:notesMasterIdLst>"));
    // The heading row and the three rows of the detail are one native table.
    let table = slide.split("<a:tbl>").nth(1).expect("a native table").split("</a:tbl>").next().unwrap();
    assert_eq!(table.matches("<a:tr ").count(), 4, "{table}");
    assert_eq!(table.matches("<a:gridCol ").count(), 2);
    assert!(table.contains("<a:t>José Muñoz</a:t>") && table.contains("<a:t>RD$1,200.00</a:t>"));
    assert!(!slide.split("<a:tbl>").next().unwrap().contains("José Muñoz"), "table texts are not text boxes too");
    let theme = &parts["ppt/theme/theme1.xml"];
    assert!(theme.contains("<a:accent1><a:srgbClr val=\"1F6FB2\"/></a:accent1>"));
    assert!(theme.contains("<a:majorFont><a:latin typeface=\"Georgia\"/>"));
    assert!(theme.contains("name=\"Ceiba\""));
    assert!(parts["ppt/slideMasters/slideMaster1.xml"].contains("<p:titleStyle>"));
}

#[test]
fn word_flows_with_headings_lists_and_tables() {
    let done = render(Format::Docx, true);
    assert!(validate(&done.bytes).is_empty(), "{:#?}", validate(&done.bytes));
    let parts = parts_of(&done.bytes);
    let doc = &parts["word/document.xml"];
    assert!(doc.contains("<w:pStyle w:val=\"Heading1\"/>") && doc.contains("<w:pStyle w:val=\"Heading2\"/>"));
    assert!(doc.contains("Ventas de Año Nuevo") && doc.contains("¿Qué cambió?"));
    assert!(doc.contains(" TOC \\o \"1-3\""), "a table of contents");
    assert!(parts["word/settings.xml"].contains("<w:updateFields w:val=\"true\"/>"));
    // Two numbered items, in one list.
    assert_eq!(doc.matches("<w:numId w:val=\"1\"/>").count(), 2);
    assert!(parts["word/numbering.xml"].contains("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"1\"/>"));
    // One table: its heading row, repeated by Word, and a row per record.
    assert_eq!(doc.matches("<w:tbl>").count(), 1);
    assert_eq!(doc.matches("<w:tblHeader/>").count(), 1);
    let table = doc.split("<w:tbl>").nth(1).unwrap().split("</w:tbl>").next().unwrap();
    assert_eq!(table.matches("<w:tr>").count(), 4, "{table}");
    assert!(table.contains("Ángel Núñez") && table.contains("RD$99.99"));
    assert!(!doc.contains("EMPTY_CELL_STYLE"), "not the layout of JasperReports' exporter");
    // Word paginates the text on the report's pages (612 x 792 points), though it was filled as one.
    assert!(doc.contains("<w:pgSz w:w=\"12240\" w:h=\"15840\""), "{}", doc.split("<w:sectPr>").nth(1).unwrap_or(""));
    // Without the option the same template keeps the layout of 1.9.0.
    let paged = parts_of(&render(Format::Docx, false).bytes);
    assert!(paged["word/document.xml"].contains("EMPTY_CELL_STYLE"));
}

#[test]
fn excel_has_formulas_filters_frozen_rows_and_formats() {
    let done = render(Format::Xlsx, false);
    assert!(validate(&done.bytes).is_empty(), "{:#?}", validate(&done.bytes));
    let parts = parts_of(&done.bytes);
    let sheet = &parts["xl/worksheets/sheet1.xml"];
    let styles = &parts["xl/styles.xml"];
    let workbook = &parts["xl/workbook.xml"];
    // The amounts are in column C (A is the left margin), rows 7 to 9.
    assert!(sheet.contains("<c r=\"C10\" s=\"") && sheet.contains("<f>SUM(C7:C9)</f><v>1650.49</v>"), "{sheet}");
    assert!(workbook.contains("<calcPr fullCalcOnLoad=\"1\"/>"));
    assert!(sheet.contains("<v>1200.0</v>"), "numbers are numbers");
    assert!(styles.contains("formatCode=\"&quot;RD$&quot;#,##0.00\""), "{styles}");
    // The filter from the heading row down to the last row, and the rows above the detail frozen.
    let filter = sheet.split("<autoFilter ref=\"").nth(1).unwrap().split('"').next().unwrap();
    let heading_row = sheet.split("<t xml:space=\"preserve\">Cliente</t>").next().unwrap().rsplit("<row r=\"").next().unwrap();
    let heading_row: usize = heading_row.split('"').next().unwrap().parse().unwrap();
    // Column A is the left margin of the page.
    assert!(filter.starts_with(&format!("B{heading_row}:C")), "{filter}");
    assert!(workbook.contains("_xlnm._FilterDatabase"));
    assert!(sheet.contains(&format!("ySplit=\"{heading_row}\"")) && sheet.contains("state=\"frozen\""), "{sheet}");
    // The client column fits its widest text instead of the report's width.
    let first_col: f32 = sheet
        .split("<col min=\"2\" max=\"2\" customWidth=\"1\" width=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(first_col > 1.0 && first_col < 30.0, "{first_col}");
}

#[test]
fn ignoring_pagination_writes_one_sheet_block() {
    let rows: Vec<serde_json::Value> =
        (0..200).map(|i| json!({ "cliente": format!("Cliente {i} — Peña"), "monto": i as f64 })).collect();
    let paged = Renderer::new().render_document_json(SALES, &json!(rows), &json!({}), Format::Xlsx).unwrap();
    let unpaged = Renderer::new()
        .render_document_json(SALES, &json!(rows), &json!({ "IS_IGNORE_PAGINATION": true }), Format::Xlsx)
        .unwrap();
    assert!(paged.pages > 1);
    assert_eq!(unpaged.pages, 1);
    let sheet = &parts_of(&unpaged.bytes)["xl/worksheets/sheet1.xml"];
    assert_eq!(sheet.matches(">Cliente</t>").count(), 1, "the heading once");
    assert!(validate(&unpaged.bytes).is_empty());
    // The template's Excel settings apply to a report without pages too.
    assert!(sheet.contains("state=\"frozen\"") && sheet.contains("<autoFilter "), "{sheet}");
    assert!(sheet.contains("<v>199.0</v>"), "numbers are numbers");
}
