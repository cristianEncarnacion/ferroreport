//! What the Office Open XML exporters ([`crate::docx`], [`crate::pptx`]) share: the parts of the
//! package every document has (relationships, properties) and the pictures it carries.

use crate::image::{ImageData, Pixels};
use crate::xlsx::escape;
use std::collections::HashMap;
use std::fmt::Write as _;

pub(crate) mod chart;

#[cfg(test)]
pub(crate) mod structure;
#[cfg(test)]
mod chart_tests;
#[cfg(test)]
mod tests;

pub(crate) const RELATIONSHIPS_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";

/// The relationship type of a picture.
pub(crate) const IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

/// The package's own relationships: its main part (`main`) and its properties.
pub(crate) fn root_rels(main: &str) -> String {
    format!(
        "{RELATIONSHIPS_HEAD}<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"{main}\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/></Relationships>\n"
    )
}

/// The document's title and creator.
pub(crate) fn core_xml(title: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>ferroreport</dc:creator></cp:coreProperties>\n",
        escape(title)
    )
}

/// The application that wrote the document.
pub(crate) const APP: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>ferroreport</Application></Properties>\n";

/// One relationship of a part.
pub(crate) fn relationship(out: &mut String, id: &str, kind: &str, target: &str, external: bool) {
    let mode = if external { " TargetMode=\"External\"" } else { "" };
    let _ = write!(out, "\n <Relationship Id=\"{}\" Type=\"{kind}\" Target=\"{}\"{mode}/>", escape(id), escape(target));
}

/// The pictures of a document: each image once however often it is used, and the pictures
/// drawn for charts and barcodes. Files are named `img_<n>.<ext>`.
#[derive(Default)]
pub(crate) struct Media {
    /// Every file name, in order.
    pub names: Vec<String>,
    /// Files not yet written to the package: name and bytes.
    pub pending: Vec<(String, Vec<u8>)>,
    /// Pictures of images already made, by image identifier.
    by_image: HashMap<usize, String>,
    /// The native charts of the document, in order (the first is chart 1).
    pub charts: Vec<crate::chart::native::NativeChart>,
}

impl Media {
    fn push(&mut self, ext: &str, bytes: Vec<u8>) -> String {
        let name = format!("img_{}.{ext}", self.names.len());
        self.names.push(name.clone());
        self.pending.push((name.clone(), bytes));
        name
    }

    /// The file of an image (JPEG as it is, anything else as PNG).
    pub fn image(&mut self, data: &ImageData) -> Option<String> {
        if let Some(n) = self.by_image.get(&data.id) {
            return Some(n.clone());
        }
        let (ext, bytes) = match &data.pixels {
            Pixels::Jpeg { data, .. } => ("jpg", data.clone()),
            Pixels::Raw { samples, gray, alpha } => {
                ("png", crate::xlsx::encode_png(data.width, data.height, samples, *gray, alpha.as_deref())?)
            }
            Pixels::Svg(svg) => {
                let (w, h) = crate::svg::picture_size(&svg.tree);
                ("png", crate::svg::png(&svg.tree, w, h)?)
            }
        };
        let name = self.push(ext, bytes);
        self.by_image.insert(data.id, name.clone());
        Some(name)
    }

    /// A PNG drawn for the document (a chart, a barcode).
    pub fn png(&mut self, bytes: Vec<u8>) -> String {
        self.push("png", bytes)
    }
}

impl Media {
    /// A native chart of the document: its number, from 1.
    pub fn chart(&mut self, chart: &crate::chart::native::NativeChart) -> usize {
        self.charts.push(chart.clone());
        self.charts.len()
    }

    /// Writes the charts of the document under `dir` (`word`, `ppt`).
    pub fn write_charts<W: std::io::Write>(&mut self, zip: &mut crate::zip::ZipStream<W>, dir: &str) -> crate::Result<()> {
        for (i, c) in self.charts.iter().enumerate() {
            chart::write_parts(zip, dir, i + 1, c)?;
        }
        Ok(())
    }

    /// The content types of the charts of the document under `dir`.
    pub fn chart_types(&self, dir: &str) -> String {
        let paths: Vec<String> = (1..=self.charts.len()).map(|n| chart::chart_path(dir, n)).collect();
        chart::content_types(paths.iter().map(String::as_str))
    }
}

/// The relationship id of chart `n` in a document.
pub(crate) fn chart_rel_id(n: usize) -> String {
    format!("rIdChart{n}")
}

/// The alternative text of a picture or chart, as an attribute (`descr="..."`), empty when none.
pub(crate) fn descr(alt: Option<&str>) -> String {
    match alt.map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => format!(" descr=\"{}\"", escape(a)),
        None => String::new(),
    }
}

/// What a picture says in words: its element's description, else the chart's own.
pub(crate) fn alt_of(e: &crate::print::ElementInfo, drawn: &[crate::print::PrintItem]) -> Option<String> {
    e.alt
        .clone()
        .or_else(|| crate::chart::native::find(drawn).and_then(|m| m.description().map(str::to_string)))
}

/// The data of the chart a picture element draws, when Office can draw it natively.
pub(crate) fn native_chart<'a>(
    e: &crate::print::ElementInfo,
    drawn: &'a [crate::print::PrintItem],
) -> Option<&'a crate::chart::native::NativeChart> {
    match e.shape {
        crate::print::Shape::Picture { symbol: None } => {
            crate::chart::native::find(drawn).and_then(|m| m.native.as_ref())
        }
        _ => None,
    }
}
