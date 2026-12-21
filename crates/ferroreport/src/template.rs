//! ferroreport's own template format (`.ferro`): the same reports as JRXML, written as an
//! indented outline that reads like a document.
//!
//! ```text
//! // A list of employees.
//! report "Employees" lang=en
//!   style Base default fontName="DejaVu Sans" fontSize=10
//!   field name String
//!   field salary Double
//!   variable total Double calculation=Sum : $F{salary}
//!
//!   title 40
//!     h1 0,0 555x30 fontSize=18 : Employees
//!   columnHeader 20
//!     staticText 0,0 300x20 bold : Name
//!     staticText 300,0 255x20 bold hTextAlign=Right : Salary
//!   detail 20
//!     textField 0,0 300x20 : $F{name}
//!     textField 300,0 255x20 pattern=#,##0.00 hTextAlign=Right : $F{salary}
//!   summary 20
//!     textField 300,0 255x20 bold hTextAlign=Right : $V{total}
//! ```
//!
//! Each line is one node of a JasperReports 7 template: its name (for an element, its kind),
//! then its attributes as `name=value` (quoted when the value has spaces; a bare `name` means
//! `name=true`), then after ` : ` its text or main expression. Lines indented under it are its
//! children. A text that spans lines follows a line that ends in ` :`, indented one level
//! more; `:= "..."` gives one as a JSON string. Lines starting with `//` are comments.
//!
//! What makes it shorter than JRXML:
//!
//! - An element's position and size come first, as `x,y` and `widthxheight`.
//! - A band's height comes after its name (`title 40`); `detail 20` is a detail section with
//!   one band of that height (the same for `groupHeader` and `groupFooter`).
//! - Fields, parameters, variables, styles, groups and properties take their name (and class)
//!   as words: `field amount BigDecimal`. Common classes need no package.
//! - The main expression of a node goes after ` : ` (a text field's value, a static text's
//!   text, a variable's expression, a parameter's default value, a group's expression).
//! - The page is `page=A4` (A3, A5, Letter, Legal, or `595x842`), `landscape`, `margins=20`.
//!   Without them a report is A4 with 20-point margins.
//!
//! Positions are optional. Parts without one are placed one under another, as wide as their
//! band or frame; a `row` puts its parts side by side, each as wide as it says (`120` points,
//! `40%`, or a fraction of what is left: `2fr`); `gap=` spaces them. A part placed this way
//! floats down when what is above it grows, and a text field grows with its text, so the band
//! flows like a document. A band without a height is as tall as what is in it.
//!
//! ```text
//!   def money value
//!     textField pattern=#,##0.00 hTextAlign=Right : {{value}}
//!   detail gap=2
//!     row height=16
//!       textField 3fr : $F{name}
//!       use money 1fr value=$F{salary}
//!     textField height=12 italic : $F{notes}
//! ```
//!
//! `def name param...` makes a part (or several) to use again: `use name param=value` puts a
//! copy where it is, with `{{param}}` replaced; other words on the `use` line go to the first
//! part it makes. All of this happens when the template is read, so the result is ordinary
//! JRXML that JasperReports renders the same way.
//!
//! Short forms, for people who do not come from JasperReports (each compiles to the JRXML of
//! its long form, which still works):
//!
//! ```text
//!   detail
//!     text bold : Invoice {number} · {customer}
//!     text align=right pattern=#,##0.00 : ={qty} * {price}
//!     text color=red background=#FFEEEE size=8 : Overdue
//! ```
//!
//! - `{name}` in an expression is `$F{name}` (not in strings or comments, nor where Java puts a
//!   brace; in a Groovy or JavaScript report braces are left to the language).
//! - `text` is a static text, or a text field when its text has holes: `{name}`, `$F{}`,
//!   `$P{}`, `$V{}` or `$R{}`. `{total}` alone is the field itself (so `pattern=` formats it),
//!   and a text that starts with `=` is an expression. `\{`, `\}`, `\$`, `\=` and `\\` are the
//!   characters themselves.
//! - On elements and styles: `color=` (forecolor), `background=` (backcolor, and
//!   `mode=Opaque`), `align=` and `valign=` (text or image alignment), `size=` (font size), with
//!   colors by name (`red`, `gray`...) as JasperReports names them, or in hex.
//! - A field written as `{name}` need not be declared: it is declared where it is used (the
//!   report, or the list or table it is in) with class `Object`, so its values keep the type the
//!   data gives them.
//!
//! What makes it accessible by default: reports written in it produce tagged PDFs (for screen
//! readers) unless the report says `tagged=false`, in the language of `lang=` (or the
//! renderer's locale). `h1` to `h6` are headings (a static text tagged as one), `tag=th`
//! (or any other tag) says what an element is, and `alt="..."` describes an image.
//!
//! Anything JRXML 7 can say, the format can say: a node it has no shorthand for is written
//! with its plain name and attributes. [`to_jrxml`] and [`from_jrxml`] convert between the two
//! without losing anything.

use crate::convert::{self, JrxmlVersion};
use crate::error::{Error, Result};
use crate::xml::{self, Node};

/// The file extension of templates in this format.
pub const EXTENSION: &str = "ferro";

/// Whether `source` is in this format rather than XML.
pub fn is_template(source: &str) -> bool {
    let rest = source.trim_start_matches('\u{feff}');
    for line in rest.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        return !t.starts_with('<');
    }
    false
}

/// Compiles a template in this format to JRXML (as JasperReports 7 writes it).
pub fn to_jrxml(source: &str) -> Result<String> {
    to_jrxml_with(source, None)
}

/// Compiles a template whose `import` lines are read with `load` (from the template's folder
/// and the resource folders, as subreports are).
pub fn to_jrxml_with(source: &str, load: Option<crate::jrxml::Loader>) -> Result<String> {
    let items = parse_lines(source)?;
    let items = imports(items, load, 0)?;
    let items = expand_definitions(items)?;
    let items = logic(items)?;
    let mut roots = items.into_iter();
    let root = roots.next().ok_or_else(|| err(0, "the template is empty"))?;
    if let Some(extra) = roots.next() {
        return Err(err(extra.line, "a template has one `report` (or `styles`) at the top; indent the rest under it"));
    }
    let node = match root.head.as_str() {
        "report" | "jasperReport" => report(&root)?,
        "styles" | "jasperTemplate" => {
            let mut out = desugar(&root, "", None)?;
            out.name = "jasperTemplate".into();
            short_forms(&mut out, false);
            out
        }
        other => return Err(err(root.line, &format!("a template starts with `report`, not `{other}`"))),
    };
    Ok(convert::write(&node))
}

/// Writes a JRXML template (JasperReports 6 or 7) in this format.
pub fn from_jrxml(source: &str) -> Result<String> {
    let v7 = match convert::jrxml_version(source)? {
        JrxmlVersion::V6 => convert::jrxml_to_v7(source)?,
        JrxmlVersion::V7 => source.to_string(),
    };
    let root = xml::parse_raw(&v7)?;
    let mut out = Writer::default();
    match root.name.as_str() {
        "jasperReport" => out.report(&root),
        "jasperTemplate" => {
            out.line(0, "styles", &root, &[], None);
            for c in &root.children {
                out.node(c, "jasperTemplate", 1);
            }
        }
        other => return Err(Error::Xml(format!("<{other}> is not a JRXML template"))),
    }
    Ok(out.text)
}

fn err(line: usize, message: &str) -> Error {
    if line == 0 {
        Error::template(message)
    } else {
        Error::template(format!("line {line}: {message}"))
    }
}

// ---------------------------------------------------------------------------------------------
// Reading: lines into an outline

#[derive(Debug, Clone)]
struct Item {
    line: usize,
    head: String,
    tokens: Vec<Token>,
    text: Option<String>,
    kids: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// A word, or a quoted string (`"..."`).
    Word(String),
    /// `name=value`.
    Pair(String, String),
}

fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

fn parse_lines(source: &str) -> Result<Vec<Item>> {
    let lines: Vec<&str> = source.trim_start_matches('\u{feff}').lines().collect();
    // (indent, item) for the open items; finished ones go into their parent.
    let mut stack: Vec<(usize, Item)> = Vec::new();
    let mut roots = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let raw = lines[i].trim_end_matches('\r');
        let number = i + 1;
        i += 1;
        let content = raw.trim();
        if content.is_empty() || content.starts_with("//") {
            continue;
        }
        let indent = indent_of(raw);
        let (head, tokens, text) = parse_line(content).map_err(|m| err(number, &m))?;
        let text = match text {
            LineText::None => None,
            LineText::Inline(t) => Some(t),
            LineText::Block => {
                // The lines indented under this one, as they are (less this line's indent
                // and one level).
                let mut block: Vec<&str> = Vec::new();
                let mut cut = None;
                while i < lines.len() {
                    let l = lines[i].trim_end_matches('\r');
                    if !l.trim().is_empty() && indent_of(l) <= indent {
                        break;
                    }
                    if cut.is_none() && !l.trim().is_empty() {
                        cut = Some(indent_of(l));
                    }
                    block.push(l);
                    i += 1;
                }
                while block.last().is_some_and(|l| l.trim().is_empty()) {
                    block.pop();
                }
                let cut = cut.unwrap_or(indent + 2);
                let body: Vec<String> = block.iter().map(|l| strip_indent(l, cut)).collect();
                Some(body.join("\n"))
            }
        };
        let item = Item { line: number, head, tokens, text, kids: Vec::new() };
        while let Some((top, _)) = stack.last() {
            if *top >= indent {
                let (_, done) = stack.pop().expect("checked");
                attach(&mut stack, &mut roots, done);
            } else {
                break;
            }
        }
        stack.push((indent, item));
    }
    while let Some((_, done)) = stack.pop() {
        attach(&mut stack, &mut roots, done);
    }
    Ok(roots)
}

fn attach(stack: &mut [(usize, Item)], roots: &mut Vec<Item>, item: Item) {
    match stack.last_mut() {
        Some((_, parent)) => parent.kids.push(item),
        None => roots.push(item),
    }
}

/// `line` without its first `cut` columns of indentation (tabs count 4).
fn strip_indent(line: &str, cut: usize) -> String {
    let mut col = 0;
    for (i, c) in line.char_indices() {
        if col >= cut || (c != ' ' && c != '\t') {
            return line[i..].to_string();
        }
        col += if c == '\t' { 4 } else { 1 };
    }
    String::new()
}

enum LineText {
    None,
    Inline(String),
    Block,
}

fn parse_line(content: &str) -> std::result::Result<(String, Vec<Token>, LineText), String> {
    let mut rest = content;
    let mut head = None;
    let mut tokens = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return Ok((head.unwrap_or_default(), tokens, LineText::None));
        }
        // The text: ` : text`, ` :` at the end (a block follows), or ` := "json"`.
        if head.is_some() {
            if let Some(json) = rest.strip_prefix(":=") {
                let json = json.trim();
                let text: String =
                    serde_json::from_str(json).map_err(|e| format!("after `:=` a JSON string is expected ({e})"))?;
                return Ok((head.unwrap_or_default(), tokens, LineText::Inline(text)));
            }
            if rest == ":" {
                return Ok((head.unwrap_or_default(), tokens, LineText::Block));
            }
            if let Some(t) = rest.strip_prefix(": ") {
                return Ok((head.unwrap_or_default(), tokens, LineText::Inline(t.to_string())));
            }
        }
        // A quoted first argument to `import` is a file, not an XML attribute.
        let quoted_import = head.as_deref() == Some("import") && tokens.is_empty() && rest.starts_with('"');
        let (token, after) = read_token(rest)?;
        if let (true, Token::Word(name)) = (quoted_import, &token) {
            if !is_template_import(name) {
                return Err(format!("unsupported template import `{name}`: use a .ferro or .jrtx file"));
            }
        }
        rest = after;
        match (&head, token) {
            (None, Token::Word(w)) => head = Some(w),
            (None, Token::Pair(..)) => return Err("a line starts with a name, not `name=value`".into()),
            (Some(_), t) => tokens.push(t),
        }
    }
}

fn read_token(s: &str) -> std::result::Result<(Token, &str), String> {
    if s.starts_with('"') {
        let (value, rest) = read_quoted(s)?;
        return Ok((Token::Word(value), rest));
    }
    let end = s.find([' ', '\t']).unwrap_or(s.len());
    let word = &s[..end];
    if let Some(eq) = word.find('=').filter(|i| *i > 0) {
        let key = &word[..eq];
        let after = &s[eq + 1..];
        if after.starts_with('"') {
            let (value, rest) = read_quoted(after)?;
            return Ok((Token::Pair(key.to_string(), value), rest));
        }
        let vend = after.find([' ', '\t']).unwrap_or(after.len());
        return Ok((Token::Pair(key.to_string(), after[..vend].to_string()), &after[vend..]));
    }
    Ok((Token::Word(word.to_string()), &s[end..]))
}

/// A JSON string at the start of `s`, and what follows it.
fn read_quoted(s: &str) -> std::result::Result<(String, &str), String> {
    let bytes = s.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => {
                let value: String = serde_json::from_str(&s[..=i]).map_err(|e| format!("bad quoted value {}: {e}", &s[..=i]))?;
                return Ok((value, &s[i + 1..]));
            }
            _ => i += 1,
        }
    }
    Err(format!("a quoted value is not closed: {s}"))
}

// ---------------------------------------------------------------------------------------------
// Reading: the outline into JRXML 7

/// Element kinds (`<element kind="...">`); `h1`..`h6` are headings.
const ELEMENTS: &[&str] = &[
    "staticText",
    "textField",
    "image",
    "line",
    "rectangle",
    "ellipse",
    "frame",
    "subreport",
    "break",
    "elementGroup",
    "component",
    "generic",
    "crosstab",
    "chart",
];

/// Sections whose first word is a height.
const BANDS: &[&str] = &[
    "background",
    "title",
    "pageHeader",
    "columnHeader",
    "columnFooter",
    "pageFooter",
    "lastPageFooter",
    "summary",
    "noData",
    "band",
];

/// Sections that hold bands: `detail 20` is one band of that height.
const SECTIONS: &[&str] = &["detail", "groupHeader", "groupFooter"];

const TAG_PROPERTY: &str = "net.sf.jasperreports.export.accessibility.tag";
const TAGGED_PROPERTY: &str = "net.sf.jasperreports.export.pdf.tagged";
const LANGUAGE_PROPERTY: &str = "net.sf.jasperreports.export.pdf.tag.language";
const PDFA_PROPERTY: &str = "net.sf.jasperreports.export.pdfa.conformance";

/// Classes that may be written without their package.
const CLASSES: &[(&str, &str)] = &[
    ("String", "java.lang.String"),
    ("Integer", "java.lang.Integer"),
    ("Long", "java.lang.Long"),
    ("Short", "java.lang.Short"),
    ("Byte", "java.lang.Byte"),
    ("Double", "java.lang.Double"),
    ("Float", "java.lang.Float"),
    ("Boolean", "java.lang.Boolean"),
    ("Number", "java.lang.Number"),
    ("Object", "java.lang.Object"),
    ("Character", "java.lang.Character"),
    ("BigDecimal", "java.math.BigDecimal"),
    ("BigInteger", "java.math.BigInteger"),
    ("Date", "java.util.Date"),
    ("Timestamp", "java.sql.Timestamp"),
    ("Time", "java.sql.Time"),
    ("SqlDate", "java.sql.Date"),
    ("Collection", "java.util.Collection"),
    ("List", "java.util.List"),
    ("Map", "java.util.Map"),
    ("Image", "java.awt.Image"),
    ("InputStream", "java.io.InputStream"),
    ("DataSource", "net.sf.jasperreports.engine.JRDataSource"),
];

fn long_class(name: &str) -> String {
    CLASSES.iter().find(|(s, _)| *s == name).map(|(_, l)| l.to_string()).unwrap_or_else(|| name.to_string())
}

fn short_class(name: &str) -> String {
    CLASSES.iter().find(|(_, l)| *l == name).map(|(s, _)| s.to_string()).unwrap_or_else(|| name.to_string())
}

/// Page sizes by name, in points (portrait).
const PAGES: &[(&str, f32, f32)] =
    &[("A4", 595.0, 842.0), ("A3", 842.0, 1191.0), ("A5", 420.0, 595.0), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0)];

const DEFAULT_MARGIN: &str = "20";

/// The words a node takes before its flags, by node name (and the name of its parent).
fn slots(name: &str, parent: &str) -> &'static [&'static str] {
    match name {
        "field" | "variable" | "measure" => &["name", "class"],
        "parameter" if matches!(parent, "jasperReport" | "dataset" | "element") => &["name", "class"],
        "parameter" | "propertyExpression" | "style" | "group" | "sortField" | "scriptlet" | "rowGroup" | "columnGroup"
        | "hyperlinkParameter" => &["name"],
        "dataset" if parent == "jasperReport" => &["name"],
        "property" => &["name", "value"],
        "query" => &["language"],
        "bucket" => &["class"],
        _ => &[],
    }
}

/// The child a node's ` : text` goes into (`""`: the node's own text).
fn main_text(name: &str, kind: Option<&str>, parent: &str) -> Option<&'static str> {
    Some(match (name, kind) {
        ("element", Some("staticText")) => "text",
        ("element", Some("textField" | "image" | "subreport")) => "expression",
        ("parameter", _) if matches!(parent, "jasperReport" | "dataset") => "defaultValueExpression",
        ("field", _) => "description",
        ("variable" | "group" | "bucket" | "measure" | "parameter" | "hyperlinkParameter", _) => "expression",
        ("element" | "component" | "jasperReport" | "dataset" | "style" | "band" | "detail", _) => return None,
        _ => "",
    })
}

fn report(root: &Item) -> Result<Node> {
    let mut out = desugar(root, "", None)?;
    out.name = "jasperReport".into();
    short_forms(&mut out, true);
    // The page: page=A4 landscape margins=20, or the plain JRXML attributes.
    let mut page = PAGES[0];
    let mut landscape = false;
    let mut margins: Option<String> = None;
    let mut lang = None;
    let mut tagged = true;
    let mut pdfa = None;
    let mut attrs = Vec::new();
    for (k, v) in std::mem::take(&mut out.attrs) {
        match k.as_str() {
            "page" => {
                page = match PAGES.iter().find(|p| p.0.eq_ignore_ascii_case(&v)) {
                    Some(p) => *p,
                    None => {
                        let (w, h) = size(&v)
                            .ok_or_else(|| err(root.line, &format!("page={v}: say A4, A3, A5, Letter, Legal or WIDTHxHEIGHT")))?;
                        ("", w, h)
                    }
                }
            }
            "landscape" => landscape = v == "true",
            "margins" => margins = Some(v),
            "lang" => lang = Some(v),
            "tagged" => tagged = v != "false",
            "pdfa" => pdfa = Some(v),
            _ => attrs.push((k, v)),
        }
    }
    let has = |a: &[(String, String)], k: &str| a.iter().any(|(n, _)| n == k);
    let (mut w, mut h) = (page.1, page.2);
    if landscape {
        std::mem::swap(&mut w, &mut h);
        if !has(&attrs, "orientation") {
            attrs.push(("orientation".into(), "Landscape".into()));
        }
    }
    let set_default = |attrs: &mut Vec<(String, String)>, k: &str, v: String| {
        if !has(attrs, k) {
            attrs.push((k.to_string(), v));
        }
    };
    set_default(&mut attrs, "pageWidth", fmt(w));
    set_default(&mut attrs, "pageHeight", fmt(h));
    // margins=20, or 20,30 (top and bottom, left and right), or 20,30,20,30 (top, right,
    // bottom, left).
    let m: Vec<String> = margins.as_deref().unwrap_or(DEFAULT_MARGIN).split(',').map(|s| s.trim().to_string()).collect();
    let (top, right, bottom, left) = match m.as_slice() {
        [a] => (a.clone(), a.clone(), a.clone(), a.clone()),
        [v, hz] => (v.clone(), hz.clone(), v.clone(), hz.clone()),
        [t, r, b, l] => (t.clone(), r.clone(), b.clone(), l.clone()),
        _ => return Err(err(root.line, "margins= takes one, two or four numbers")),
    };
    set_default(&mut attrs, "topMargin", top);
    set_default(&mut attrs, "rightMargin", right);
    set_default(&mut attrs, "bottomMargin", bottom);
    set_default(&mut attrs, "leftMargin", left);
    if !has(&attrs, "columnWidth") {
        let num = |k: &str| attrs.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.parse::<f32>().ok()).unwrap_or(0.0);
        let count = num("columnCount").max(1.0);
        let spacing = num("columnSpacing");
        let width = ((num("pageWidth") - num("leftMargin") - num("rightMargin") - spacing * (count - 1.0)) / count).floor();
        attrs.push(("columnWidth".into(), fmt(width)));
    }
    out.attrs = attrs;
    // Accessible by default: a tagged PDF, in the report's language.
    let mut props = Vec::new();
    let has_prop = |n: &Node, name: &str| n.children.iter().any(|c| c.name == "property" && c.attr("name") == Some(name));
    if tagged && !has_prop(&out, TAGGED_PROPERTY) {
        props.push(property(TAGGED_PROPERTY, "true"));
    }
    if let Some(lang) = lang.filter(|_| !has_prop(&out, LANGUAGE_PROPERTY)) {
        props.push(property(LANGUAGE_PROPERTY, &lang));
    }
    if let Some(p) = pdfa.filter(|_| !has_prop(&out, PDFA_PROPERTY)) {
        let value = if p.to_ascii_lowercase().starts_with("pdfa") { p } else { format!("pdfa{p}") };
        props.push(property(PDFA_PROPERTY, &value));
    }
    out.children.splice(0..0, props);
    order_report(&mut out);
    lay_out_report(&mut out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Definitions: `def name param...` and `use name param=value...`

/// How deep definitions may use one another, and how many parts they may make in all: a
/// template cannot grow without end.
const MAX_USE_DEPTH: usize = 16;
const MAX_EXPANDED: usize = 100_000;

fn is_template_import(name: &str) -> bool {
    name.ends_with(".ferro") || name.ends_with(".jrtx") || name.contains('/')
}

/// Takes the `def` blocks out of the outline and puts a copy of one wherever a `use` names it,
/// with `{{param}}` replaced by the value the `use` gives.
/// `import "parts.ferro"`: the lines of another template (its definitions, styles, fields...)
/// in place of the import. A file whose top is `styles` or `report` gives what is under it.
fn imports(items: Vec<Item>, load: Option<crate::jrxml::Loader>, depth: usize) -> Result<Vec<Item>> {
    let mut out = Vec::with_capacity(items.len());
    for mut item in items {
        // `import "parts.ferro"` is a file; `import java.text.*` stays JRXML's class import.
        let file = match (item.head.as_str(), item.tokens.first()) {
            ("import", Some(Token::Word(w))) if is_template_import(w) => Some(w.clone()),
            _ => None,
        };
        let Some(name) = file else {
            item.kids = imports(std::mem::take(&mut item.kids), load, depth)?;
            out.push(item);
            continue;
        };
        if depth >= 16 {
            return Err(err(item.line, "imports nested more than 16 deep (does a file import itself?)"));
        }
        let load = load.ok_or_else(|| {
            err(item.line, "`import` needs the template to be read from a file or with resource folders, where it looks")
        })?;
        let bytes = load(&name)
            .ok_or_else(|| err(item.line, &format!("`{name}` was not found next to the template or in its resource folders")))?;
        let text = String::from_utf8(bytes).map_err(|_| err(item.line, &format!("`{name}` is not UTF-8 text")))?;
        let mut roots = parse_lines(&text).map_err(|e| Error::template(format!("in `{name}`: {e}")))?;
        if roots.len() == 1 && matches!(roots[0].head.as_str(), "styles" | "report" | "jasperTemplate") {
            roots = std::mem::take(&mut roots[0].kids);
        }
        out.extend(imports(roots, Some(load), depth + 1)?);
    }
    Ok(out)
}

/// `if : condition` and `each : list` blocks, written as what JasperReports knows: a frame that
/// prints only when the condition holds (and takes no room when it does not), and a list
/// component over the rows of a nested list, whose `field` lines declare their fields.
fn logic(mut items: Vec<Item>) -> Result<Vec<Item>> {
    fn rewrite(items: Vec<Item>, datasets: &mut Vec<Item>, n: &mut usize) -> Result<Vec<Item>> {
        let mut out = Vec::with_capacity(items.len());
        for mut item in items {
            item.kids = rewrite(std::mem::take(&mut item.kids), datasets, n)?;
            let line = item.line;
            let plain = |head: &str, tokens: Vec<Token>, text: Option<String>, kids: Vec<Item>| Item {
                line,
                head: head.to_string(),
                tokens,
                text,
                kids,
            };
            match item.head.as_str() {
                "if" => {
                    let condition = item.text.take().ok_or_else(|| err(line, "`if` needs a condition: if : $F{total} > 0"))?;
                    let mut kids = vec![plain("printWhenExpression", Vec::new(), Some(condition), Vec::new())];
                    kids.extend(item.kids);
                    let mut tokens = item.tokens;
                    tokens.push(Token::Pair("removeLineWhenBlank".into(), "true".into()));
                    out.push(plain("frame", tokens, None, kids));
                }
                "each" => {
                    let list = item.text.take().ok_or_else(|| err(line, "`each` needs a list: each : $F{lines}"))?;
                    *n += 1;
                    let name = format!("each{n}");
                    let (declared, parts): (Vec<Item>, Vec<Item>) = item
                        .kids
                        .into_iter()
                        .partition(|k| matches!(k.head.as_str(), "field" | "variable" | "parameter" | "sortField" | "group"));
                    datasets.push(plain("dataset", vec![Token::Word(name.clone())], None, declared));
                    let source = if list.trim_start().starts_with("new ") {
                        list
                    } else {
                        format!("new net.sf.jasperreports.engine.data.JRMapCollectionDataSource({})", list.trim())
                    };
                    let run = plain(
                        "datasetRun",
                        vec![Token::Pair("subDataset".into(), name)],
                        None,
                        vec![plain("dataSourceExpression", Vec::new(), Some(source), Vec::new())],
                    );
                    let contents = plain("contents", Vec::new(), None, parts);
                    let list =
                        plain("list", vec![Token::Pair("printOrder".into(), "Vertical".into())], None, vec![run, contents]);
                    out.push(plain("component", item.tokens, None, vec![list]));
                }
                _ => out.push(item),
            }
        }
        Ok(out)
    }
    let mut datasets = Vec::new();
    let mut n = 0;
    for root in &mut items {
        root.kids = rewrite(std::mem::take(&mut root.kids), &mut datasets, &mut n)?;
        // The datasets go first, where JasperReports expects them.
        let kids = std::mem::take(&mut root.kids);
        root.kids = std::mem::take(&mut datasets);
        root.kids.extend(kids);
    }
    Ok(items)
}

fn expand_definitions(items: Vec<Item>) -> Result<Vec<Item>> {
    fn collect(items: Vec<Item>, defs: &mut Vec<Item>) -> Vec<Item> {
        let mut out = Vec::with_capacity(items.len());
        for mut item in items {
            if item.head == "def" {
                defs.push(item);
            } else {
                item.kids = collect(std::mem::take(&mut item.kids), defs);
                out.push(item);
            }
        }
        out
    }
    let mut defs = Vec::new();
    let items = collect(items, &mut defs);
    let mut count = 0usize;
    expand(items, &defs, 0, &mut count)
}

fn expand(items: Vec<Item>, defs: &[Item], depth: usize, count: &mut usize) -> Result<Vec<Item>> {
    let mut out = Vec::with_capacity(items.len());
    for mut item in items {
        *count += 1;
        if *count > MAX_EXPANDED {
            return Err(err(item.line, &format!("the template makes more than {MAX_EXPANDED} parts with its definitions")));
        }
        if item.head != "use" {
            item.kids = expand(std::mem::take(&mut item.kids), defs, depth, count)?;
            out.push(item);
            continue;
        }
        if depth >= MAX_USE_DEPTH {
            return Err(err(item.line, &format!("definitions use one another more than {MAX_USE_DEPTH} deep")));
        }
        let Some(Token::Word(name)) = item.tokens.first().cloned() else {
            return Err(err(item.line, "`use` needs the name of a definition: use money value=$F{amount}"));
        };
        let def = defs
            .iter()
            .find(|d| matches!(d.tokens.first(), Some(Token::Word(n)) if *n == name))
            .ok_or_else(|| err(item.line, &format!("no definition called `{name}` (write it with `def {name}`)")))?;
        let params: Vec<String> =
            def.tokens.iter().skip(1).filter_map(|t| if let Token::Word(w) = t { Some(w.clone()) } else { None }).collect();
        // The values given for the parameters, and the rest: attributes for what the
        // definition makes.
        let mut values: Vec<(String, String)> = Vec::new();
        let mut extra: Vec<Token> = Vec::new();
        for t in item.tokens.iter().skip(1) {
            match t {
                Token::Pair(k, v) if params.contains(k) => values.push((k.clone(), v.clone())),
                other => extra.push(other.clone()),
            }
        }
        if let Some(text) = &item.text {
            // `use money : $F{amount}` gives the first parameter.
            if let Some(first) = params.first().filter(|p| !values.iter().any(|(k, _)| k == *p)) {
                values.push((first.clone(), text.clone()));
            }
        }
        for p in &params {
            if !values.iter().any(|(k, _)| k == p) {
                return Err(err(item.line, &format!("`use {name}` needs {p}=...")));
            }
        }
        let mut made = def.kids.clone();
        for m in &mut made {
            substitute(m, &values);
        }
        if let Some(first) = made.first_mut() {
            first.tokens.extend(extra);
        }
        // What the copy makes may use other definitions.
        out.extend(expand(made, defs, depth + 1, count)?);
    }
    Ok(out)
}

/// `{{name}}` replaced by its value everywhere in an outline node.
fn substitute(item: &mut Item, values: &[(String, String)]) {
    let fill = |s: &str| -> String {
        let mut s = s.to_string();
        for (k, v) in values {
            s = s.replace(&format!("{{{{{k}}}}}"), v);
        }
        s
    };
    item.head = fill(&item.head);
    for t in &mut item.tokens {
        *t = match t {
            Token::Word(w) => Token::Word(fill(w)),
            Token::Pair(k, v) => Token::Pair(fill(k), fill(v)),
        };
    }
    if let Some(text) = &item.text {
        item.text = Some(fill(text));
    }
    for k in &mut item.kids {
        substitute(k, values);
    }
}

// ---------------------------------------------------------------------------------------------
// Automatic layout: parts without a position are placed one under another, `row` puts parts
// side by side, and widths may be fractions (`2fr`) or shares (`40%`) of what is there.

/// Bands as wide as the page between its margins (the others are as wide as a column).
const PAGE_WIDE: &[&str] = &["title", "pageHeader", "pageFooter", "lastPageFooter", "summary", "noData", "background"];

fn num_attr(n: &Node, k: &str) -> Option<f32> {
    n.attr(k).and_then(|v| v.trim().parse::<f32>().ok())
}

fn set_attr(n: &mut Node, k: &str, v: f32) {
    let v = fmt(v);
    match n.attrs.iter_mut().find(|(a, _)| a == k) {
        Some((_, old)) => *old = v,
        None => n.attrs.push((k.to_string(), v)),
    }
}

/// Places the parts of every band that has parts without a position.
fn lay_out_report(report: &mut Node) -> Result<()> {
    let page = num_attr(report, "pageWidth").unwrap_or(595.0);
    let printable = page - num_attr(report, "leftMargin").unwrap_or(20.0) - num_attr(report, "rightMargin").unwrap_or(20.0);
    let column = num_attr(report, "columnWidth").unwrap_or(printable);
    // The bands of a detail section or a group, whose parts are as wide as a column.
    fn walk(n: &mut Node, width: f32) -> Result<()> {
        for c in &mut n.children {
            match c.name.as_str() {
                "band" => lay_out_band(c, width)?,
                "groupHeader" | "groupFooter" => walk(c, width)?,
                _ => {}
            }
        }
        Ok(())
    }
    // Two passes: page-wide bands with the printable width, the rest with the column's.
    for c in &mut report.children {
        match c.name.as_str() {
            name if PAGE_WIDE.contains(&name) => lay_out_band(c, printable)?,
            "detail" | "group" | "columnHeader" | "columnFooter" => {
                if c.name == "columnHeader" || c.name == "columnFooter" {
                    lay_out_band(c, column)?;
                } else {
                    walk(c, column)?;
                }
            }
            _ => {}
        }
    }
    size_lists(report)
}

/// Whether a part needs placing: it has no position, or a width that is a share.
fn needs_layout(n: &Node) -> bool {
    matches!(n.name.as_str(), "row" | "stack")
        || (n.name == "element"
            && n.attr("kind") != Some("elementGroup")
            && (n.attr("x").is_none() || n.attr("y").is_none() || n.attr("width").is_some_and(|w| w.parse::<f32>().is_err())))
}

fn lay_out_band(band: &mut Node, width: f32) -> Result<()> {
    let gap = num_attr(band, "gap").unwrap_or(0.0);
    band.attrs.retain(|(k, _)| k != "gap");
    if !band.children.iter().any(needs_layout) {
        return Ok(());
    }
    let kids = std::mem::take(&mut band.children);
    let (kids, used) = stack(kids, 0.0, 0.0, width, gap)?;
    band.children = kids;
    if band.attr("height").is_none() {
        set_attr(band, "height", used);
    }
    Ok(())
}

/// The width a part asks for out of `width`: points, a share (`40%`) or `None` for fractions.
fn fixed_width(spec: &str, width: f32) -> Option<f32> {
    if let Some(p) = spec.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().map(|p| (width * p / 100.0).floor());
    }
    if spec.ends_with("fr") {
        return None;
    }
    spec.trim().parse().ok()
}

fn fraction(spec: &str) -> f32 {
    spec.strip_suffix("fr").and_then(|f| f.trim().parse().ok()).unwrap_or(1.0)
}

/// Lays `kids` one under another from `top`, `left`, `width` wide; returns them (rows and
/// stacks dissolved into their parts) and where the last one ends.
fn stack(kids: Vec<Node>, left: f32, top: f32, width: f32, gap: f32) -> Result<(Vec<Node>, f32)> {
    let mut out = Vec::with_capacity(kids.len());
    let mut y = top;
    let mut placed_any = false;
    for mut kid in kids {
        match kid.name.as_str() {
            "row" => {
                let row_gap = num_attr(&kid, "gap").unwrap_or(4.0);
                let height = num_attr(&kid, "height");
                let parts = std::mem::take(&mut kid.children);
                let (parts, h) = row(parts, left, y, width, row_gap, height, placed_any)?;
                out.extend(parts);
                y += h + gap;
                placed_any = true;
            }
            "stack" => {
                let inner_gap = num_attr(&kid, "gap").unwrap_or(gap);
                let w = kid.attr("width").and_then(|s| fixed_width(s, width)).unwrap_or(width);
                let parts = std::mem::take(&mut kid.children);
                let (parts, end) = stack(parts, left, y, w, inner_gap)?;
                out.extend(parts);
                y = end + gap;
                placed_any = true;
            }
            "element" if needs_layout(&kid) => {
                let w = kid.attr("width").map(|s| fixed_width(s, width).unwrap_or(width)).unwrap_or(width);
                let x = num_attr(&kid, "x").unwrap_or(0.0) + left;
                let h = num_attr(&kid, "height").unwrap_or(20.0);
                set_attr(&mut kid, "x", x);
                let ky = num_attr(&kid, "y").map(|v| v + top).unwrap_or(y);
                set_attr(&mut kid, "y", ky);
                set_attr(&mut kid, "width", w);
                set_attr(&mut kid, "height", h);
                flow(&mut kid, placed_any);
                lay_out_frame(&mut kid)?;
                // A frame (or a list) may have grown to hold its parts.
                let h = num_attr(&kid, "height").unwrap_or(h);
                y = num_attr(&kid, "y").unwrap_or(y) + h + gap;
                placed_any = true;
                out.push(kid);
            }
            _ => {
                if kid.name == "element" {
                    let end = num_attr(&kid, "y").unwrap_or(0.0) + num_attr(&kid, "height").unwrap_or(0.0);
                    y = y.max(end + gap);
                    lay_out_frame(&mut kid)?;
                }
                out.push(kid);
            }
        }
    }
    Ok((out, (y - gap).max(top)))
}

/// Lays `parts` side by side at `top`; returns them and the row's height.
fn row(
    parts: Vec<Node>,
    left: f32,
    top: f32,
    width: f32,
    gap: f32,
    height: Option<f32>,
    below: bool,
) -> Result<(Vec<Node>, f32)> {
    let specs: Vec<String> = parts.iter().map(|p| p.attr("width").unwrap_or("1fr").to_string()).collect();
    let gaps = gap * parts.len().saturating_sub(1) as f32;
    let fixed: f32 = specs.iter().filter_map(|s| fixed_width(s, width)).sum();
    let fractions: f32 = specs.iter().filter(|s| fixed_width(s, width).is_none()).map(|s| fraction(s)).sum();
    let free = (width - fixed - gaps).max(0.0);
    // As tall as it says, or as its tallest part, or 20 points.
    let tallest =
        parts.iter().filter_map(|p| num_attr(p, "height")).fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.max(h))));
    let h = height.or(tallest).unwrap_or(20.0);
    let mut x = left;
    let mut out = Vec::with_capacity(parts.len());
    let n = parts.len();
    for (i, (mut p, spec)) in parts.into_iter().zip(specs).enumerate() {
        let mut w = fixed_width(&spec, width).unwrap_or_else(|| (free * fraction(&spec) / fractions.max(1e-6)).floor());
        // The last part takes what rounding left, so the row is as wide as its container.
        if i + 1 == n && fixed_width(&spec, width).is_none() {
            w = (left + width - x).max(0.0);
        }
        if p.name == "element" {
            set_attr(&mut p, "x", x);
            set_attr(&mut p, "y", top);
            set_attr(&mut p, "width", w);
            if p.attr("height").is_none() {
                set_attr(&mut p, "height", h);
            }
            flow(&mut p, below);
            lay_out_frame(&mut p)?;
            out.push(p);
        } else if p.name == "stack" {
            let inner_gap = num_attr(&p, "gap").unwrap_or(0.0);
            let kids = std::mem::take(&mut p.children);
            let (kids, _) = stack(kids, x, top, w, inner_gap)?;
            out.extend(kids);
        } else {
            out.push(p);
        }
        x += w + gap;
    }
    // As tall as its tallest part once frames have grown to hold theirs.
    let grown = out
        .iter()
        .filter(|p| p.name == "element")
        .filter_map(|p| Some(num_attr(p, "y")? - top + num_attr(p, "height")?))
        .fold(h, f32::max);
    Ok((out, grown))
}

/// A placed part goes down when what is above it grows (Float), and a text field grows with
/// its text, unless they say otherwise: the band flows.
fn flow(n: &mut Node, below: bool) {
    if below && n.attr("positionType").is_none() {
        n.attrs.push(("positionType".into(), "Float".into()));
    }
    if n.attr("kind") == Some("textField") && n.attr("textAdjust").is_none() {
        n.attrs.push(("textAdjust".into(), "StretchHeight".into()));
    }
}

/// The parts of a frame, laid out inside it (and those of a list's row).
fn lay_out_frame(n: &mut Node) -> Result<()> {
    if n.attr("kind") == Some("component") {
        return lay_out_list(n);
    }
    if n.attr("kind") != Some("frame") || !n.children.iter().any(needs_layout) {
        return Ok(());
    }
    let width = num_attr(n, "width").unwrap_or(0.0);
    let gap = num_attr(n, "gap").unwrap_or(0.0);
    n.attrs.retain(|(k, _)| k != "gap");
    let (els, others): (Vec<Node>, Vec<Node>) =
        std::mem::take(&mut n.children).into_iter().partition(|c| matches!(c.name.as_str(), "element" | "row" | "stack"));
    let (els, used) = stack(els, 0.0, 0.0, width, gap)?;
    n.children = others;
    n.children.extend(els);
    if num_attr(n, "height").is_none_or(|h| h < used) {
        set_attr(n, "height", used);
    }
    Ok(())
}

/// A list component's row (`contents`): as wide as the component, its parts laid out in it,
/// and the component as tall as the row.
fn lay_out_list(n: &mut Node) -> Result<()> {
    let width = num_attr(n, "width").unwrap_or(0.0);
    let mut height = num_attr(n, "height");
    for list in n.children.iter_mut().filter(|c| c.name == "component" && c.attr("kind") == Some("list")) {
        for contents in list.children.iter_mut().filter(|c| c.name == "contents") {
            let w = num_attr(contents, "width").unwrap_or(width);
            if contents.children.iter().any(needs_layout) {
                if contents.attr("width").is_none() {
                    set_attr(contents, "width", w);
                }
                let (parts, used) = stack(std::mem::take(&mut contents.children), 0.0, 0.0, w, 0.0)?;
                contents.children = parts;
                if contents.attr("height").is_none() {
                    set_attr(contents, "height", used);
                }
            }
            if contents.attr("height").is_none() {
                set_attr(contents, "height", height.unwrap_or(20.0));
            }
            height = Some(height.unwrap_or(0.0).max(num_attr(contents, "height").unwrap_or(0.0)));
        }
    }
    if let Some(h) = height {
        set_attr(n, "height", h);
    }
    Ok(())
}

/// Lists placed by coordinates still need their row's size.
fn size_lists(n: &mut Node) -> Result<()> {
    for c in &mut n.children {
        size_lists(c)?;
    }
    if n.name == "element" && n.attr("kind") == Some("component") {
        lay_out_list(n)?;
    }
    Ok(())
}

fn fmt(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn size(s: &str) -> Option<(f32, f32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn property(name: &str, value: &str) -> Node {
    Node {
        name: "property".into(),
        attrs: vec![("name".into(), name.into()), ("value".into(), value.into())],
        ..Default::default()
    }
}

/// Puts the report's children in the order JasperReports 7 reads them in.
fn order_report(n: &mut Node) {
    const ORDER: &[&str] = &[
        "property",
        "propertyExpression",
        "import",
        "template",
        "style",
        "dataset",
        "scriptlet",
        "parameter",
        "query",
        "field",
        "sortField",
        "variable",
        "filterExpression",
        "group",
        "background",
        "title",
        "pageHeader",
        "columnHeader",
        "detail",
        "columnFooter",
        "pageFooter",
        "lastPageFooter",
        "summary",
        "noData",
    ];
    let rank = |c: &Node| ORDER.iter().position(|o| *o == c.name).unwrap_or(ORDER.len());
    n.children.sort_by_key(rank);
}

/// One outline node as JRXML 7, its parent being `parent` (with `parent_kind`).
fn desugar(item: &Item, parent: &str, parent_kind: Option<&str>) -> Result<Node> {
    let head = item.head.as_str();
    let mut out = Node::default();
    let mut heading = None;
    // What the node is.
    let in_component = parent == "element" && parent_kind == Some("component");
    // `text`: a static text, or a text field when it refers to something. Under an element
    // other than a frame, `text` is still the static text's own `<text>`, as in 1.0.
    let short_text = head == "text" && !(parent == "element" && parent_kind != Some("frame"));
    let mut text = item.text.clone();
    let mut implied: Vec<String> = Vec::new();
    if let Some(level) = head.strip_prefix('h').and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=6).contains(l)) {
        out.name = "element".into();
        out.attrs.push(("kind".into(), "staticText".into()));
        heading = Some(level);
    } else if short_text && !in_component {
        out.name = "element".into();
        let kind = match text.as_deref().map(text_part).transpose().map_err(|m| err(item.line, &m))? {
            None => "staticText",
            Some(TextPart::Static(s)) => {
                text = Some(s);
                "staticText"
            }
            Some(TextPart::Field(expression, names)) => {
                text = Some(expression);
                implied = names;
                "textField"
            }
        };
        out.attrs.push(("kind".into(), kind.into()));
    } else if in_component && !matches!(head, "property" | "propertyExpression" | "printWhenExpression") {
        out.name = "component".into();
        out.attrs.push(("kind".into(), head.into()));
    } else if ELEMENTS.contains(&head) && !clashes(head, parent) {
        out.name = "element".into();
        out.attrs.push(("kind".into(), head.into()));
    } else if head == "report" {
        out.name = "jasperReport".into();
    } else {
        out.name = head.to_string();
    }
    let name = out.name.clone();
    let kind = out.attr("kind").map(str::to_string);
    let is_element = name == "element";

    // Words and pairs.
    let slots = if head == "report" || head == "jasperReport" { &["name"][..] } else { slots(&name, parent) };
    let mut slot = 0;
    let mut extra = Vec::new();
    // Friendlier attribute names (`color=`, `align=`...), on elements and styles. The JRXML
    // name wins when both are given: the short one is then left as it is, as in 1.0.
    let target = match (name.as_str(), kind.as_deref()) {
        ("style", _) => Some(AliasTarget::Text),
        ("element", Some("staticText" | "textField")) => Some(AliasTarget::Text),
        ("element", Some("image")) => Some(AliasTarget::Image),
        ("element", _) => Some(AliasTarget::Other),
        _ => None,
    };
    let given = |key: &str| item.tokens.iter().any(|t| matches!(t, Token::Pair(k, _) if k == key));
    for t in &item.tokens {
        if let (Some(target), Token::Pair(k, v)) = (target, t) {
            if let Some(pairs) = alias(k, v, target) {
                if !given(pairs[0].0) {
                    for (k, v) in pairs {
                        // `background=` makes the element opaque, unless it says its mode.
                        if !(k == "mode" && given("mode")) {
                            out.attrs.push((k.to_string(), v));
                        }
                    }
                    continue;
                }
            }
        }
        match t {
            Token::Pair(k, v) => match (is_element, k.as_str()) {
                (true, "tag") => extra.push(property(TAG_PROPERTY, v)),
                (true, "alt") => {
                    let mut e = Node { name: "hyperlinkTooltipExpression".into(), ..Default::default() };
                    e.text = java_string(v);
                    extra.push(e);
                }
                // A chart's title and subtitle as plain text: `title="Sales by month"` is the
                // `titleExpression` of that literal (the expressions of the long form still work).
                (true, "title" | "subtitle") if kind.as_deref() == Some("chart") => {
                    let mut e = Node { name: format!("{k}Expression"), ..Default::default() };
                    e.text = java_string(v);
                    extra.push(e);
                }
                (_, "class") => out.attrs.push(("class".into(), long_class(v))),
                _ => out.attrs.push((k.clone(), v.clone())),
            },
            Token::Word(w) => {
                if slot < slots.len() {
                    let key = slots[slot];
                    let value = if key == "class" { long_class(w) } else { w.clone() };
                    out.attrs.push((key.to_string(), value));
                    slot += 1;
                } else if is_element && w.contains(',') && geometry(w, ',').is_some() {
                    let (x, y) = geometry(w, ',').expect("checked");
                    out.attrs.push(("x".into(), x));
                    out.attrs.push(("y".into(), y));
                } else if is_element && geometry(w, 'x').is_some() {
                    let (wd, ht) = geometry(w, 'x').expect("checked");
                    out.attrs.push(("width".into(), wd));
                    out.attrs.push(("height".into(), ht));
                } else if (is_element || name == "stack") && (is_share(w) || w.parse::<f32>().is_ok()) {
                    out.attrs.push(("width".into(), w.clone()));
                } else if (BANDS.contains(&name.as_str()) || SECTIONS.contains(&name.as_str()) || name == "row")
                    && w.parse::<f32>().is_ok()
                {
                    out.attrs.push(("height".into(), w.clone()));
                } else {
                    out.attrs.push((w.clone(), "true".into()));
                }
            }
        }
    }
    if let Some(level) = heading {
        extra.insert(0, property(TAG_PROPERTY, &format!("h{level}")));
    }

    // Children.
    let mut kids = Vec::new();
    for k in &item.kids {
        kids.push(desugar(k, &name, kind.as_deref())?);
    }

    // The text.
    if let Some(text) = &text {
        match main_text(&name, kind.as_deref(), parent) {
            Some("") => out.text = text.clone(),
            Some(child) => {
                let mut main = Node { name: child.into(), text: text.clone(), ..Default::default() };
                if !implied.is_empty() {
                    // Taken off again by `short_forms`, which declares these fields.
                    main.attrs.push((IMPLIED.into(), implied.join(" ")));
                }
                kids.insert(0, main)
            }
            None => return Err(err(item.line, &format!("`{head}` has no text after ` : `"))),
        }
    }

    // `detail 20`: a section with one band.
    // (A table column's groupHeader and groupFooter hold cells, not bands.)
    if SECTIONS.contains(&name.as_str()) && matches!(parent, "jasperReport" | "group") {
        let height = out.attrs.iter().position(|(k, _)| k == "height");
        // `detail 20`, or a detail whose parts are laid out for it.
        let loose = height.is_none() && !kids.is_empty() && kids.iter().all(|k| !matches!(k.name.as_str(), "band" | "part"));
        if height.is_some() || loose {
            let mut band = Node { name: "band".into(), ..Default::default() };
            if let Some(i) = height {
                band.attrs.push(out.attrs.remove(i));
            }
            band.attrs.append(&mut out.attrs);
            band.children = kids;
            kids = vec![band];
        }
    }

    // Element children in the order JasperReports reads them: what comes before the
    // element's own content, then the rest.
    if is_element {
        let first: Vec<Node> = extra.into_iter().collect();
        let (props, rest): (Vec<Node>, Vec<Node>) =
            kids.into_iter().partition(|c| matches!(c.name.as_str(), "property" | "propertyExpression"));
        let mut all = rest;
        let tooltip = first.iter().any(|c| c.name == "hyperlinkTooltipExpression");
        let (tip, first): (Vec<Node>, Vec<Node>) = first.into_iter().partition(|c| c.name == "hyperlinkTooltipExpression");
        if tooltip {
            let at = all.iter().position(|c| c.name == "box").unwrap_or(all.len());
            all.splice(at..at, tip);
        }
        // Before the element's pen, paragraph and box, as JasperReports 7 writes them (and as
        // `convert` writes JRXML 6 as 7), so that a template reads back the same.
        let at = all
            .iter()
            .position(|c| matches!(c.name.as_str(), "box" | "pen" | "paragraph" | "borderSplitType"))
            .unwrap_or(all.len());
        all.splice(at..at, first.into_iter().chain(props));
        out.children = all;
    } else {
        out.children = extra;
        out.children.extend(kids);
    }
    Ok(out)
}

/// Whether `head` under `parent` is a plain node that shares its name with an element kind
/// (a multiple axis chart's `<chart>`, a book part's `<component>`).
fn clashes(head: &str, parent: &str) -> bool {
    (head == "chart" && parent == "axis") || (head == "component" && parent == "part")
}

/// `2fr` or `40%`: a width that is a share of what is there.
fn is_share(w: &str) -> bool {
    let n = w.strip_suffix("fr").or_else(|| w.strip_suffix('%'));
    n.is_some_and(|n| n.is_empty() || n.parse::<f32>().is_ok())
}

/// `"12,30"` -> ("12", "30") for `,`; `"100x20"` -> ("100", "20") for `x`.
fn geometry(w: &str, sep: char) -> Option<(String, String)> {
    let (a, b) = w.split_once(sep)?;
    let ok = |s: &str| !s.is_empty() && s.parse::<f32>().is_ok();
    (ok(a) && ok(b)).then(|| (a.to_string(), b.to_string()))
}

/// A Java string literal for `s`.
fn java_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of a Java string literal, if `s` is exactly one with simple escapes.
fn java_literal(s: &str) -> Option<String> {
    let inner = s.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return None,
            '\\' => out.push(match chars.next()? {
                '"' => '"',
                '\\' => '\\',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                _ => return None,
            }),
            c => out.push(c),
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Short forms (1.1): `{name}` for `$F{name}`, `text` with holes, friendlier attribute names,
// and fields that need no declaration. Each is written as the JRXML its long form gives, and
// none of them changes what a 1.0 template means (tests/ferro_compat.rs).

/// The attribute that carries, from `desugar` to `short_forms`, the fields a `text` part
/// refers to as `{name}`. It never reaches the JRXML.
const IMPLIED: &str = "\u{0}implied";

/// What a `text` part makes.
enum TextPart {
    /// A static text, with the escapes taken out.
    Static(String),
    /// A text field: its expression, and the fields it names as `{name}`.
    Field(String, Vec<String>),
}

/// `Invoice {number}` is `"Invoice " + $F{number}`; `{total}` alone is `$F{total}` (so a
/// `pattern=` formats it); `$P{}`, `$V{}` and `$R{}` are holes too; `={qty} * {price}` is an
/// expression; text without holes is static. `\{`, `\}`, `\$`, `\=` and `\\` are the
/// characters themselves.
fn text_part(text: &str) -> std::result::Result<TextPart, String> {
    if let Some(formula) = text.strip_prefix('=') {
        let formula = formula.trim_start();
        if formula.trim().is_empty() {
            return Err("after `=` an expression is expected: text : ={qty} * {price}".into());
        }
        return Ok(match short_refs(formula) {
            Some((expression, names)) => TextPart::Field(expression, names),
            None => TextPart::Field(formula.to_string(), Vec::new()),
        });
    }
    enum Seg {
        Lit(String),
        Ref(String),
    }
    let cs: Vec<char> = text.chars().collect();
    let mut segs: Vec<Seg> = Vec::new();
    let mut names = Vec::new();
    let mut lit = String::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '\\' && matches!(cs.get(i + 1), Some('{' | '}' | '$' | '=' | '\\')) {
            lit.push(cs[i + 1]);
            i += 2;
            continue;
        }
        let reference = if c == '$' && matches!(cs.get(i + 1), Some('F' | 'P' | 'V' | 'R')) && cs.get(i + 2) == Some(&'{') {
            let close = cs[i + 3..].iter().position(|c| matches!(c, '}' | '{' | '\n')).map(|p| p + i + 3);
            close.filter(|e| cs[*e] == '}' && *e > i + 3).map(|e| (cs[i..=e].iter().collect::<String>(), e + 1))
        } else if c == '{' && (i == 0 || cs[i - 1] != '{') {
            field_ref(&cs, i).map(|e| {
                let name: String = cs[i + 1..e].iter().collect();
                names.push(name.clone());
                (format!("$F{{{name}}}"), e + 1)
            })
        } else {
            None
        };
        match reference {
            Some((r, next)) => {
                if !lit.is_empty() {
                    segs.push(Seg::Lit(std::mem::take(&mut lit)));
                }
                segs.push(Seg::Ref(r));
                i = next;
            }
            None => {
                lit.push(c);
                i += 1;
            }
        }
    }
    if !segs.iter().any(|s| matches!(s, Seg::Ref(_))) {
        return Ok(TextPart::Static(lit));
    }
    if !lit.is_empty() {
        segs.push(Seg::Lit(lit));
    }
    let mut parts: Vec<String> = segs
        .iter()
        .map(|s| {
            if let Seg::Ref(r) = s {
                r.clone()
            } else if let Seg::Lit(l) = s {
                java_string(l)
            } else {
                unreachable!()
            }
        })
        .collect();
    // `{a}{b}` joins two texts, not two numbers.
    if parts.len() > 1 && matches!((&segs[0], &segs[1]), (Seg::Ref(_), Seg::Ref(_))) {
        parts.insert(0, "\"\"".into());
    }
    Ok(TextPart::Field(parts.join(" + "), names))
}

/// Where `{name}` starts at `i`: the index of its `}`. A name is letters, digits and `_`,
/// not starting with a digit, in parts joined by `.` (a JSON path); `{{` and `}}` are not one.
fn field_ref(cs: &[char], i: usize) -> Option<usize> {
    let mut j = i + 1;
    loop {
        if !cs.get(j).is_some_and(|c| c.is_alphabetic() || *c == '_') {
            return None;
        }
        while cs.get(j).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            j += 1;
        }
        match cs.get(j) {
            Some('.') => j += 1,
            Some('}') if cs.get(j + 1) != Some(&'}') => return Some(j),
            _ => return None,
        }
    }
}

/// `{name}` written as `$F{name}` in an expression, and the names; `None` when there is none.
/// Not inside strings, characters or comments, and not where Java puts a brace: after a name,
/// `)` or `]` (a method's or array's body, `$F{}` itself), `->`, another brace or `$P!`.
fn short_refs(expr: &str) -> Option<(String, Vec<String>)> {
    let cs: Vec<char> = expr.chars().collect();
    let mut out = String::with_capacity(expr.len() + 8);
    let mut names = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        let skip_to = match c {
            '"' | '\'' => {
                let mut j = i + 1;
                while j < cs.len() && cs[j] != c {
                    j += if cs[j] == '\\' { 2 } else { 1 };
                }
                (j + 1).min(cs.len())
            }
            '/' if cs.get(i + 1) == Some(&'/') => cs[i..].iter().position(|c| *c == '\n').map_or(cs.len(), |p| i + p),
            '/' if cs.get(i + 1) == Some(&'*') => {
                (i + 2..cs.len().saturating_sub(1)).find(|j| cs[*j] == '*' && cs[*j + 1] == '/').map_or(cs.len(), |j| j + 2)
            }
            '{' => {
                if let Some(end) = field_ref(&cs, i).filter(|_| brace_may_be_field(&cs[..i])) {
                    let name: String = cs[i + 1..end].iter().collect();
                    out.push_str("$F{");
                    out.push_str(&name);
                    out.push('}');
                    names.push(name);
                    i = end + 1;
                    continue;
                }
                i + 1
            }
            _ => i + 1,
        };
        out.extend(&cs[i..skip_to]);
        i = skip_to;
    }
    (!names.is_empty()).then_some((out, names))
}

fn brace_may_be_field(before: &[char]) -> bool {
    let mut end = before.len();
    while end > 0 && before[end - 1].is_whitespace() {
        end -= 1;
    }
    let Some(&last) = end.checked_sub(1).map(|i| &before[i]) else { return true };
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    match last {
        c if word(c) => false,
        ')' | ']' | '{' | '}' | '.' | '"' | '\'' => false,
        '>' => !(end >= 2 && before[end - 2] == '-'),
        '!' => !(end >= 2 && word(before[end - 2])),
        _ => true,
    }
}

#[derive(Clone, Copy)]
enum AliasTarget {
    /// Text elements and styles.
    Text,
    Image,
    Other,
}

/// A friendlier attribute as the JRXML attributes it stands for (the first is the one it
/// replaces); `None` when `key` is not one, or `value` is not one it knows (left as written).
fn alias(key: &str, value: &str, target: AliasTarget) -> Option<Vec<(&'static str, String)>> {
    let color = |v: &str| -> Option<String> {
        let v = v.trim();
        if v.starts_with('#') || v.starts_with("rgb(") || v.starts_with("rgba(") {
            return Some(v.to_string());
        }
        convert::named_color(if v.eq_ignore_ascii_case("grey") { "gray" } else { v }).map(str::to_string)
    };
    let lower = value.trim().to_ascii_lowercase();
    let one = |k: &'static str, v: &str| Some(vec![(k, v.to_string())]);
    match (key, target) {
        ("color", _) => one("forecolor", &color(value)?),
        ("background", _) => Some(vec![("backcolor", color(value)?), ("mode", "Opaque".into())]),
        ("align", AliasTarget::Text) => one(
            "hTextAlign",
            match lower.as_str() {
                "left" => "Left",
                "center" => "Center",
                "right" => "Right",
                "justify" | "justified" => "Justified",
                _ => return None,
            },
        ),
        ("valign", AliasTarget::Text) => one("vTextAlign", vertical(&lower)?),
        ("align", AliasTarget::Image) => one(
            "hImageAlign",
            match lower.as_str() {
                "left" => "Left",
                "center" => "Center",
                "right" => "Right",
                _ => return None,
            },
        ),
        ("valign", AliasTarget::Image) => one("vImageAlign", vertical(&lower)?),
        ("size", AliasTarget::Text) if value.trim().parse::<f32>().is_ok_and(|s| s > 0.0) => one("fontSize", value.trim()),
        _ => None,
    }
}

fn vertical(v: &str) -> Option<&'static str> {
    Some(match v {
        "top" => "Top",
        "middle" | "center" => "Middle",
        "bottom" => "Bottom",
        _ => return None,
    })
}

/// `{name}` in the report's expressions as `$F{name}`, and a field (of class Object: its values
/// keep the type the data gives them) for every name written so that is not declared where it
/// is used: the report, or the dataset of the list (`each`) or table it is in. In a report in
/// Groovy or JavaScript braces belong to the language, and only `text` parts read them.
fn short_forms(root: &mut Node, report: bool) {
    let java = root.attr("language").is_none_or(|l| l.trim().eq_ignore_ascii_case("java"));
    let mut found: Vec<(Option<String>, String)> = Vec::new();
    walk_expressions(root, None, report && java, &mut found);
    if !report {
        return;
    }
    for (scope, name) in found {
        let holder = match &scope {
            None => Some(&mut *root),
            Some(ds) => root.children.iter_mut().find(|c| c.name == "dataset" && c.attr("name") == Some(ds.as_str())),
        };
        let Some(holder) = holder else { continue };
        if holder.children.iter().any(|c| c.name == "field" && c.attr("name") == Some(name.as_str())) {
            continue;
        }
        let field = Node {
            name: "field".into(),
            attrs: vec![("name".into(), name), ("class".into(), "java.lang.Object".into())],
            ..Default::default()
        };
        // In a report the order is put right later; in a dataset, after its fields.
        let at = match holder.children.iter().rposition(|c| c.name == "field") {
            Some(i) => i + 1,
            None if scope.is_none() => holder.children.len(),
            None => holder
                .children
                .iter()
                .position(|c| matches!(c.name.as_str(), "sortField" | "variable" | "filterExpression" | "group"))
                .unwrap_or(holder.children.len()),
        };
        holder.children.insert(at, field);
    }
}

fn walk_expressions(n: &mut Node, scope: Option<String>, rewrite: bool, found: &mut Vec<(Option<String>, String)>) {
    if let Some(i) = n.attrs.iter().position(|(k, _)| k == IMPLIED) {
        let (_, names) = n.attrs.remove(i);
        found.extend(names.split(' ').map(|s| (scope.clone(), s.to_string())));
    } else if rewrite && (n.name == "expression" || n.name.ends_with("Expression")) {
        if let Some((text, names)) = short_refs(&n.text) {
            n.text = text;
            found.extend(names.into_iter().map(|s| (scope.clone(), s)));
        }
    }
    // A list, table, chart or crosstab over a subdataset: what is inside it reads that
    // dataset's fields, all but the run itself.
    let run = |c: &Node| (c.name == "datasetRun").then(|| c.attr("subDataset").map(str::to_string)).flatten();
    let inner = n.children.iter().find_map(|c| {
        run(c).or_else(|| (c.name == "dataset" && c.attr("name").is_none()).then(|| c.children.iter().find_map(run)).flatten())
    });
    let top = n.name == "jasperReport";
    for c in &mut n.children {
        let s = if top && c.name == "dataset" && c.attr("name").is_some() {
            c.attr("name").map(str::to_string)
        } else if c.name == "datasetRun" || (c.name == "dataset" && c.attr("name").is_none()) {
            scope.clone()
        } else {
            inner.clone().or_else(|| scope.clone())
        };
        walk_expressions(c, s, rewrite, found);
    }
}

// ---------------------------------------------------------------------------------------------
// Writing: JRXML 7 into the outline

#[derive(Default)]
struct Writer {
    text: String,
}

impl Writer {
    fn report(&mut self, root: &Node) {
        let mut attrs: Vec<(String, String)> = root.attrs.clone();
        let mut extra = Vec::new();
        let get = |a: &[(String, String)], k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let num = |a: &[(String, String)], k: &str| get(a, k).and_then(|v| v.parse::<f32>().ok());
        let landscape = get(&attrs, "orientation").as_deref() == Some("Landscape");
        // The page by name, when it has one.
        if let (Some(w), Some(h)) = (num(&attrs, "pageWidth"), num(&attrs, "pageHeight")) {
            let (pw, ph) = if landscape { (h, w) } else { (w, h) };
            let named = PAGES.iter().find(|p| p.1 == pw && p.2 == ph);
            attrs.retain(|(k, _)| k != "pageWidth" && k != "pageHeight" && !(landscape && k == "orientation"));
            match named {
                Some(p) if p.0 == "A4" => {}
                Some(p) => extra.push(("page".to_string(), p.0.to_string())),
                None => extra.push(("page".to_string(), format!("{}x{}", fmt(pw), fmt(ph)))),
            }
            if landscape {
                extra.push(("landscape".to_string(), "true".to_string()));
            }
        }
        // Margins, in one go. JRXML without them means 30 at the top and bottom and 20 at
        // the sides.
        let m: Vec<String> = [("topMargin", "30"), ("rightMargin", "20"), ("bottomMargin", "30"), ("leftMargin", "20")]
            .iter()
            .map(|(k, d)| get(&attrs, k).unwrap_or_else(|| d.to_string()))
            .collect();
        let said = if m.iter().all(|v| *v == m[0]) {
            m[0].clone()
        } else if m[0] == m[2] && m[1] == m[3] {
            format!("{},{}", m[0], m[1])
        } else {
            format!("{},{},{},{}", m[0], m[1], m[2], m[3])
        };
        attrs.retain(|(k, _)| !k.ends_with("Margin"));
        if said != DEFAULT_MARGIN {
            extra.push(("margins".to_string(), said));
        }
        // The column width, when it is what the page leaves.
        let page = |k: &str| {
            num(&root.attrs, k).unwrap_or(match k {
                "pageWidth" => 595.0,
                "leftMargin" | "rightMargin" => 20.0,
                _ => 0.0,
            })
        };
        let count = num(&root.attrs, "columnCount").unwrap_or(1.0).max(1.0);
        let left_over = ((page("pageWidth") - page("leftMargin") - page("rightMargin") - page("columnSpacing") * (count - 1.0))
            / count)
            .floor();
        if num(&root.attrs, "columnWidth") == Some(left_over) {
            attrs.retain(|(k, _)| k != "columnWidth");
        }
        // Accessibility: tagged unless the template does not say so.
        let mut skip = Vec::new();
        let prop = |name: &str| root.children.iter().position(|c| c.name == "property" && c.attr("name") == Some(name));
        match prop(TAGGED_PROPERTY) {
            Some(i) if root.children[i].attr("value").map(str::trim) == Some("true") => skip.push(i),
            _ => extra.push(("tagged".to_string(), "false".to_string())),
        }
        if let Some(i) = prop(LANGUAGE_PROPERTY) {
            if let Some(v) = root.children[i].attr("value") {
                extra.insert(0, ("lang".to_string(), v.to_string()));
                skip.push(i);
            }
        }
        if let Some(i) = prop(PDFA_PROPERTY) {
            if let Some(v) = root.children[i].attr("value") {
                let v = v.trim();
                extra.push(("pdfa".to_string(), v.strip_prefix("pdfa").unwrap_or(v).to_string()));
                skip.push(i);
            }
        }
        let name = get(&attrs, "name").unwrap_or_default();
        attrs.retain(|(k, _)| k != "name");
        let mut words = vec![quote(&name)];
        for (k, v) in extra.iter().chain(attrs.iter()) {
            words.push(pair(k, v, true));
        }
        self.text.push_str(&format!("report {}\n", words.join(" ")));
        for (i, c) in root.children.iter().enumerate() {
            if !skip.contains(&i) {
                self.node(c, "jasperReport", 1);
            }
        }
    }

    fn push_line(&mut self, depth: usize, s: &str) {
        for _ in 0..depth {
            self.text.push_str("  ");
        }
        self.text.push_str(s);
        self.text.push('\n');
    }

    /// Writes `n` (a child of `parent`) at `depth`.
    fn node(&mut self, n: &Node, parent: &str, depth: usize) {
        let kind = n.attr("kind");
        let is_element = n.name == "element";
        let in_component = parent == "component-element" && n.name == "component";
        let mut head = if is_element || in_component { kind.unwrap_or("element").to_string() } else { n.name.clone() };
        let mut words: Vec<String> = Vec::new();
        let mut attrs: Vec<(String, String)> =
            n.attrs.iter().filter(|(k, _)| !((is_element || in_component) && k == "kind")).cloned().collect();
        let mut children: Vec<&Node> = n.children.iter().collect();

        // Headings and tags.
        if is_element {
            if let Some(i) = children
                .iter()
                .position(|c| c.name == "property" && c.attr("name") == Some(TAG_PROPERTY) && c.children.is_empty())
            {
                let tag = children[i].attr("value").unwrap_or_default().to_string();
                children.remove(i);
                let level = tag.strip_prefix('h').and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=6).contains(l));
                match level {
                    Some(_) if kind == Some("staticText") => head = tag.clone(),
                    _ => attrs.push(("tag".into(), tag)),
                }
            }
            if kind == Some("image") {
                if let Some(i) = children.iter().position(|c| c.name == "hyperlinkTooltipExpression" && c.attrs.is_empty()) {
                    if let Some(alt) = java_literal(&children[i].text) {
                        children.remove(i);
                        attrs.push(("alt".into(), alt));
                    }
                }
            }
        }

        // Words: the name (and class), the position and size, the height.
        let slots = slots(&n.name, parent);
        let mut all_slots = true;
        for key in slots {
            match attrs.iter().position(|(k, _)| k == key) {
                Some(i) if all_slots => {
                    let (_, v) = attrs.remove(i);
                    words.push(quote(&if *key == "class" { short_class(&v) } else { v }));
                }
                _ => all_slots = false,
            }
        }
        if is_element {
            let take =
                |attrs: &mut Vec<(String, String)>, k: &str| attrs.iter().position(|(n, _)| n == k).map(|i| attrs.remove(i).1);
            // Always said, even when 0 (JRXML 7 leaves zeros out): a part without a position
            // would be laid out by the reader.
            if kind != Some("elementGroup") {
                let (x, y) = (take(&mut attrs, "x"), take(&mut attrs, "y"));
                words.push(format!("{},{}", x.unwrap_or_else(|| "0".into()), y.unwrap_or_else(|| "0".into())));
                let (w, h) = (take(&mut attrs, "width"), take(&mut attrs, "height"));
                words.push(format!("{}x{}", w.unwrap_or_else(|| "0".into()), h.unwrap_or_else(|| "0".into())));
            }
        }
        let band_like = BANDS.contains(&n.name.as_str());
        if band_like {
            if let Some(i) = attrs.iter().position(|(k, _)| k == "height") {
                words.push(attrs.remove(i).1);
            }
        }
        // `detail 20`: a section of one band.
        let mut section_band = None;
        if SECTIONS.contains(&n.name.as_str()) && n.attrs.is_empty() && children.len() == 1 && children[0].name == "band" {
            let band = children[0];
            if let Some(h) = band.attr("height") {
                words.push(h.to_string());
                attrs.extend(band.attrs.iter().filter(|(k, _)| k != "height").cloned());
                section_band = Some(band);
            }
        }
        if let Some(band) = section_band {
            children = band.children.iter().collect();
        }
        for (k, v) in &attrs {
            let v = if k == "class" { short_class(v) } else { v.clone() };
            words.push(pair(k, &v, all_slots));
        }

        // The text: the main child's, or the node's own.
        let mut text = None;
        let leaf = children.is_empty();
        match main_text(&n.name, kind, parent) {
            Some("") if leaf && !n.text.is_empty() => text = Some(n.text.clone()),
            Some(child) if !child.is_empty() => {
                if let Some(i) = children.iter().position(|c| c.name == child && c.attrs.is_empty() && c.children.is_empty()) {
                    // The main child goes on this line only if it would be read back first.
                    let simple = !needs_block(&children[i].text);
                    if simple || children.len() == 1 {
                        text = Some(children[i].text.clone());
                        children.remove(i);
                    }
                }
            }
            _ => {}
        }
        let mut line = head.clone();
        for w in &words {
            line.push(' ');
            line.push_str(w);
        }
        match text {
            Some(t) if !needs_block(&t) => {
                line.push_str(" : ");
                line.push_str(&t);
                self.push_line(depth, &line);
            }
            Some(t) if exact_block(&t) && children.is_empty() => {
                line.push_str(" :");
                self.push_line(depth, &line);
                for l in t.split('\n') {
                    if l.is_empty() {
                        self.text.push('\n');
                    } else {
                        self.push_line(depth + 1, l);
                    }
                }
            }
            Some(t) => {
                line.push_str(" := ");
                line.push_str(&serde_json::to_string(&t).expect("strings serialize"));
                self.push_line(depth, &line);
            }
            None => self.push_line(depth, &line),
        }
        let child_parent = if is_element && kind == Some("component") { "component-element" } else { n.name.as_str() };
        for c in children {
            self.node(c, child_parent, depth + 1);
        }
    }

    fn line(&mut self, depth: usize, head: &str, n: &Node, skip: &[&str], text: Option<&str>) {
        let mut line = head.to_string();
        for (k, v) in &n.attrs {
            if !skip.contains(&k.as_str()) {
                line.push(' ');
                line.push_str(&pair(k, v, true));
            }
        }
        if let Some(t) = text {
            line.push_str(" : ");
            line.push_str(t);
        }
        self.push_line(depth, &line);
    }
}

/// A text that cannot go after ` : ` on one line.
fn needs_block(t: &str) -> bool {
    t.is_empty() || t.contains('\n') || t.contains('\r') || t.trim() != t
}

/// A text the block form gives back exactly: lines without trailing spaces, that do not
/// start or end with a blank line, that do not start with spaces.
fn exact_block(t: &str) -> bool {
    !t.is_empty()
        && !t.contains('\r')
        && !t.contains('\t')
        && !t.starts_with('\n')
        && !t.ends_with('\n')
        && t.split('\n').all(|l| l == l.trim_end())
        && !t.split('\n').next().is_some_and(|l| l.starts_with(' '))
}

/// `name=value`, quoted when needed; `name` alone for true (when `bare` allows it).
fn pair(k: &str, v: &str, bare: bool) -> String {
    if bare && v == "true" {
        return k.to_string();
    }
    format!("{k}={}", quote(v))
}

fn quote(v: &str) -> String {
    let plain = !v.is_empty()
        && !v.starts_with('"')
        && !v.starts_with(':')
        && !v.starts_with("//")
        && !v.chars().any(|c| c.is_whitespace() || c == '"' || c == '\\');
    if plain {
        v.to_string()
    } else {
        serde_json::to_string(v).expect("strings serialize")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPLOYEES: &str = r#"
// A list of employees.
report "Employees" lang=en
  style Base default fontName="DejaVu Sans" fontSize=10
  field name String
  field salary Double
  variable total Double calculation=Sum : $F{salary}

  title 40
    h1 0,0 555x30 fontSize=18 : Employees
  columnHeader 20
    staticText 0,0 300x20 bold : Name
    staticText 300,0 255x20 bold hTextAlign=Right : Salary
  detail 20
    textField 0,0 300x20 : $F{name}
    textField 300,0 255x20 pattern=#,##0.00 hTextAlign=Right : $F{salary}
    image 0,0 20x20 alt="A \"photo\"" :
      $P{photos}
        .get($F{name})
  summary 20
    textField 300,0 255x20 bold hTextAlign=Right : $V{total}
"#;

    #[test]
    fn compiles_to_jrxml_7() {
        assert!(is_template(EMPLOYEES));
        let x = to_jrxml(EMPLOYEES).unwrap();
        assert!(x.contains(r#"<jasperReport name="Employees" pageWidth="595" pageHeight="842" topMargin="20" rightMargin="20" bottomMargin="20" leftMargin="20" columnWidth="555">"#), "{x}");
        assert!(x.contains(r#"<property name="net.sf.jasperreports.export.pdf.tagged" value="true"/>"#));
        assert!(x.contains(r#"<property name="net.sf.jasperreports.export.pdf.tag.language" value="en"/>"#));
        assert!(x.contains(r#"<style name="Base" default="true" fontName="DejaVu Sans" fontSize="10"/>"#));
        assert!(x.contains(r#"<field name="salary" class="java.lang.Double"/>"#));
        assert!(x.contains(r#"<variable name="total" class="java.lang.Double" calculation="Sum">"#));
        assert!(x.contains(r#"<element kind="staticText" x="0" y="0" width="555" height="30" fontSize="18">"#));
        assert!(x.contains(r#"<property name="net.sf.jasperreports.export.accessibility.tag" value="h1"/>"#));
        assert!(x.contains(r#"<detail>"#) && x.contains(r#"<band height="20">"#));
        assert!(x.contains(r##"pattern="#,##0.00""##));
        assert!(x.contains("<expression><![CDATA[$P{photos}\n  .get($F{name})]]></expression>"), "{x}");
        assert!(x.contains(r#"<hyperlinkTooltipExpression><![CDATA["A \"photo\""]]></hyperlinkTooltipExpression>"#));
        let report = crate::jrxml::parse_report(&x).unwrap();
        assert!(report.pdf.tagged);
        assert_eq!(report.pdf.language.as_deref(), Some("en"));
        assert_eq!(report.fields.len(), 2);
        // The renderer reads the format directly.
        let direct = crate::jrxml::parse_report(EMPLOYEES).unwrap();
        assert_eq!(format!("{:?}", direct.detail), format!("{:?}", report.detail));
    }

    #[test]
    fn round_trips_through_jrxml() {
        let x = to_jrxml(EMPLOYEES).unwrap();
        let back = from_jrxml(&x).unwrap();
        assert_eq!(to_jrxml(&back).unwrap(), x, "{back}");
        assert!(back.starts_with("report Employees lang=en\n"), "{back}");
        assert!(back.contains("  detail 20\n    textField 0,0 300x20 : $F{name}\n"), "{back}");
        assert!(back.contains("    h1 0,0 555x30 fontSize=18 : Employees\n"), "{back}");
        assert!(back.contains(r#"image 0,0 20x20 alt="A \"photo\"" :"#), "{back}");
        assert!(back.contains("  field salary Double\n"), "{back}");
    }

    #[test]
    fn keeps_texts_exactly() {
        for text in ["", " padded ", "two\nlines", "tab\there", "trailing\n", "a ]]> b", "x : y", "\"quoted\""] {
            let src = format!("report r\n  title 20\n    staticText 0,0 10x10 := {}\n", serde_json::to_string(text).unwrap());
            let x = to_jrxml(&src).unwrap();
            let back = from_jrxml(&x).unwrap();
            let again = to_jrxml(&back).unwrap();
            assert_eq!(again, x, "{text:?}: {back}");
            let report = crate::jrxml::parse_report(&again).unwrap();
            let crate::model::ElementKind::Text(t) = &report.title.as_ref().unwrap().elements[0].kind else { panic!() };
            assert!(format!("{:?}", t.content).contains(&format!("{text:?}")), "{text:?} {:?}", t.content);
        }
    }

    #[test]
    fn lays_out_parts_without_coordinates() {
        let src = r##"
report r margins=20
  def money value
    textField pattern=#,##0.00 hTextAlign=Right : {{value}}
  title gap=4
    h1 height=30 : Title
    textField height=14 : "subtitle"
  detail
    row height=16 gap=5
      textField 2fr : $F{a}
      textField 100 : $F{b}
      use money 1fr value=$F{c}
"##;
        let x = to_jrxml(src).unwrap();
        // Title: stacked, the second part floats under the first.
        assert!(x.contains(r#"<title height="48">"#), "{x}");
        assert!(x.contains(r#"x="0" y="34" width="555" positionType="Float" textAdjust="StretchHeight""#), "{x}");
        // A row: 555 wide, two gaps of 5 and 100 points fixed leave 445: 296 and the rest.
        assert!(x.contains(r#"<band height="16">"#), "{x}");
        assert!(x.contains(r#"width="296" x="0" y="0" height="16""#), "{x}");
        assert!(x.contains(r#"width="100" x="301" y="0" height="16""#), "{x}");
        assert!(x.contains(r##"pattern="#,##0.00" hTextAlign="Right" width="149" x="406" y="0""##), "{x}");
        assert!(x.contains("<expression><![CDATA[$F{c}]]></expression>"), "{x}");
        // The result is a report like any other.
        let report = crate::jrxml::parse_report(&x).unwrap();
        assert_eq!(report.detail.len(), 1);
        assert_eq!(report.detail[0].elements.len(), 3);
        // Definitions say what they miss.
        let e = to_jrxml("report r\n  detail\n    use nothing\n").unwrap_err();
        assert!(e.to_string().contains("no definition called `nothing`"), "{e}");
        let e = to_jrxml("report r\n  def loop\n    use loop\n  detail\n    use loop\n").unwrap_err();
        assert!(e.to_string().contains("deep"), "{e}");
    }

    /// A report with `body` as its detail (indented under it), compiled.
    fn detail(fields: &str, body: &str) -> String {
        let body: String = body.lines().map(|l| format!("    {l}\n")).collect();
        to_jrxml(&format!("report r\n{fields}  detail 20\n{body}")).unwrap()
    }

    fn expressions(x: &str) -> Vec<&str> {
        x.split("<expression><![CDATA[").skip(1).map(|s| s.split("]]>").next().unwrap()).collect()
    }

    #[test]
    fn braces_name_fields_in_expressions() {
        let x = detail(
            "  field a Integer\n",
            "textField 0,0 10x10 : {a} * 2 + {b.c}\n\
             textField 0,0 10x10 : msg(\"{0} of {a}\", {a}) + '{' // {a}\n\
             textField 0,0 10x10 : !{flag} ? $P{p} : $P!{q} + $R{k} + {{x}}\n\
             textField 0,0 10x10 : new Object[]{a}.length + foo{a} + ( {a} ) /* {a} */",
        );
        assert_eq!(
            expressions(&x),
            [
                "$F{a} * 2 + $F{b.c}",
                "msg(\"{0} of {a}\", $F{a}) + '{' // {a}",
                "!$F{flag} ? $P{p} : $P!{q} + $R{k} + {{x}}",
                "new Object[]{a}.length + foo{a} + ( $F{a} ) /* {a} */",
            ],
            "{x}"
        );
        // Fields used without a declaration are declared, once, after those that are.
        assert!(x.contains(
            "<field name=\"a\" class=\"java.lang.Integer\"/>\n\t<field name=\"b.c\" class=\"java.lang.Object\"/>\n\t<field name=\"flag\" class=\"java.lang.Object\"/>\n\t<detail>"
        ), "{x}");
        assert_eq!(x.matches("<field name=\"a\"").count(), 1);
        // Groovy and JavaScript have their own braces.
        let g = to_jrxml("report r language=groovy\n  detail 20\n    textField 0,0 10x10 : [{a}].size()\n").unwrap();
        assert_eq!(expressions(&g), ["[{a}].size()"]);
        assert!(!g.contains("<field"), "{g}");
        // Variables, groups, conditions and lists take them too.
        let x = to_jrxml(
            "report r\n  variable t Double calculation=Sum : {amount}\n  detail\n    if : {late}\n      textField : {n}\n",
        )
        .unwrap();
        assert!(x.contains("<expression><![CDATA[$F{amount}]]></expression>"), "{x}");
        assert!(x.contains("<printWhenExpression><![CDATA[$F{late}]]></printWhenExpression>"), "{x}");
        for f in ["amount", "late", "n"] {
            assert!(x.contains(&format!("<field name=\"{f}\" class=\"java.lang.Object\"/>")), "{f}: {x}");
        }
    }

    #[test]
    fn fields_used_in_a_list_are_declared_in_its_dataset() {
        let x = to_jrxml(
            "report r\n  field lines List\n  detail\n    text : {number}\n    each : {lines}\n      field qty Integer\n      text : {product} x {qty}\n",
        )
        .unwrap();
        let (dataset, rest) = x.split_once("</dataset>").unwrap();
        assert!(
            dataset.contains(
                "<field name=\"qty\" class=\"java.lang.Integer\"/>\n\t\t<field name=\"product\" class=\"java.lang.Object\"/>"
            ),
            "{x}"
        );
        assert!(!dataset.contains("\"number\""), "{x}");
        assert!(rest.contains("<field name=\"number\" class=\"java.lang.Object\"/>"), "{x}");
        assert!(!rest.contains("\"product\" class"), "{x}");
        assert!(x.contains("JRMapCollectionDataSource($F{lines})"), "{x}");
        // The report reads like any other.
        let report = crate::jrxml::parse_report(&x).unwrap();
        assert!(report.field("number").is_some());
    }

    #[test]
    fn text_is_static_or_a_field_by_its_holes() {
        let x = detail(
            "",
            "text 0,0 10x10 : Plain {not a field} {{x}} {0}\n\
             text 0,0 10x10 : Invoice {number} · $P{who}\n\
             text 0,0 10x10 pattern=#,##0.00 : {total}\n\
             text 0,0 10x10 : {a}{b}\n\
             text 0,0 10x10 : \\{a\\} costs \\$5 \\\\ {a}\n\
             text 0,0 10x10 : ={qty} * {price}\n\
             text 0,0 10x10 : \\=1\n\
             text 0,0 10x10 :\n  Page $V{PAGE_NUMBER}\n  of \"{pages}\"",
        );
        assert!(x.contains("<text><![CDATA[Plain {not a field} {{x}} {0}]]></text>"), "{x}");
        assert!(x.contains("<text><![CDATA[=1]]></text>"), "{x}");
        assert_eq!(
            expressions(&x),
            [
                "\"Invoice \" + $F{number} + \" · \" + $P{who}",
                "$F{total}",
                "\"\" + $F{a} + $F{b}",
                "\"{a} costs $5 \\\\ \" + $F{a}",
                "$F{qty} * $F{price}",
                "\"Page \" + $V{PAGE_NUMBER} + \"\\nof \\\"\" + $F{pages} + \"\\\"\"",
            ],
            "{x}"
        );
        assert_eq!(x.matches("kind=\"staticText\"").count(), 2);
        assert_eq!(x.matches("kind=\"textField\"").count(), 6);
        assert!(x.contains(r##"kind="textField" x="0" y="0" width="10" height="10" pattern="#,##0.00""##), "{x}");
        // Placed without coordinates, a text field grows with its text, as `textField` does.
        let x = detail("", "text : {a}");
        assert!(x.contains("textAdjust=\"StretchHeight\""), "{x}");
        assert!(to_jrxml("report r\n  detail\n    text : =\n").unwrap_err().to_string().contains("line 3"));
    }

    #[test]
    fn a_static_texts_own_text_stays_its_text() {
        let src = "report r\n  title 20\n    staticText 0,0 10x10\n      box padding=2\n      text := \" {a} \"\n";
        let x = to_jrxml(src).unwrap();
        assert!(x.contains("<text><![CDATA[ {a} ]]></text>"), "{x}");
        assert!(!x.contains("<field"), "{x}");
        assert_eq!(x.matches("<element").count(), 1, "{x}");
        // In a frame, `text` is a part.
        let x = to_jrxml("report r\n  title\n    frame\n      text : {a}\n").unwrap();
        assert_eq!(x.matches("kind=\"textField\"").count(), 1, "{x}");
    }

    #[test]
    fn friendlier_attribute_names() {
        let x = detail(
            "",
            "text 0,0 10x10 color=red background=grey align=center valign=middle size=12 : a\n\
             text 0,0 10x10 color=#B00020 background=White mode=Transparent align=justify valign=bottom : b\n\
             image 0,0 10x10 align=right valign=center : \"x.png\"\n\
             rectangle 0,0 10x10 color=blue size=3 align=left\n\
             text 0,0 10x10 color=purple align=middle size=big : c\n\
             text 0,0 10x10 color=red forecolor=#000000 size=9 fontSize=10 : d",
        );
        for want in [
            r##"forecolor="#FF0000" backcolor="#808080" mode="Opaque" hTextAlign="Center" vTextAlign="Middle" fontSize="12""##,
            r##"forecolor="#B00020" backcolor="#FFFFFF" mode="Transparent" hTextAlign="Justified" vTextAlign="Bottom""##,
            r##"hImageAlign="Right" vImageAlign="Middle""##,
            // On a shape only the color means something; the rest is left as written.
            r##"forecolor="#0000FF" size="3" align="left""##,
            // Values it does not know are left as written, as are short names next to the
            // JRXML ones.
            r##"color="purple" align="middle" size="big""##,
            r##"color="red" forecolor="#000000" size="9" fontSize="10""##,
        ] {
            assert!(x.contains(want), "{want}\n{x}");
        }
        let s = to_jrxml("styles\n  style Head color=white background=#2B4C7E align=right size=11\n").unwrap();
        assert!(
            s.contains(
                r##"<style name="Head" forecolor="#FFFFFF" backcolor="#2B4C7E" mode="Opaque" hTextAlign="Right" fontSize="11"/>"##
            ),
            "{s}"
        );
    }

    #[test]
    fn short_and_long_forms_compile_the_same() {
        let pairs = [
            (
                "  detail 20\n    text 0,0 100x20 : Invoice {number}\n",
                "  field number Object\n  detail 20\n    textField 0,0 100x20 : \"Invoice \" + $F{number}\n",
            ),
            ("  field n String\n  detail\n    text : {n}\n", "  field n String\n  detail\n    textField : $F{n}\n"),
            ("  title\n    text height=14 color=#B00020 : Overdue\n", "  title\n    staticText height=14 forecolor=#B00020 : Overdue\n"),
            (
                "  style S color=gray background=yellow size=8\n",
                "  style S forecolor=#808080 backcolor=#FFFF00 mode=Opaque fontSize=8\n",
            ),
            (
                "  field qty Integer\n  detail\n    text align=right valign=middle : ={qty} * 2\n",
                "  field qty Integer\n  detail\n    textField hTextAlign=Right vTextAlign=Middle : $F{qty} * 2\n",
            ),
            (
                "  field a Integer\n  variable t Integer calculation=Sum : {a}\n  detail\n    if : {a} > 0\n      textField : {a}\n",
                "  field a Integer\n  variable t Integer calculation=Sum : $F{a}\n  detail\n    if : $F{a} > 0\n      textField : $F{a}\n",
            ),
            (
                "  detail\n    each : {lines}\n      text : {product}\n",
                "  field lines Object\n  detail\n    each : $F{lines}\n      field product Object\n      textField : $F{product}\n",
            ),
        ];
        for (short, long) in pairs {
            let a = to_jrxml(&format!("report r\n{short}")).unwrap();
            let b = to_jrxml(&format!("report r\n{long}")).unwrap();
            assert_eq!(a, b, "\n{short}\n{long}");
            // Written back, it is the long form, which reads as the same report.
            let back = from_jrxml(&a).unwrap();
            assert!(!back.contains("\n    text ") && !back.contains(" color="), "{back}");
            let read = |x: &str| format!("{:?}", crate::jrxml::parse_report(x).unwrap().detail);
            assert_eq!(read(&to_jrxml(&back).unwrap()), read(&a), "{back}");
        }
    }

    #[test]
    fn reports_errors_with_line_numbers() {
        let e = to_jrxml("report r\n  title 20\n    staticText 0,0 10x10 x=\"open\n").unwrap_err();
        assert!(e.to_string().contains("line 3"), "{e}");
        let e = to_jrxml("report r\nreport s\n").unwrap_err();
        assert!(e.to_string().contains("line 2"), "{e}");
    }
}
