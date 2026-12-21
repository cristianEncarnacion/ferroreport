//! A chart as data, for the exporters that can hand it to Office as a native chart (Word,
//! PowerPoint and Excel draw bar, line, area and pie charts from their data and let people
//! edit it), and what a chart says about itself in words (its description in tagged PDFs and
//! in the alternative text of Office pictures).
//!
//! @author Cristian Encarnacion

use super::{series_color, ChartElement, ChartKind, ChartTexts, DataKind, DataState, Edge};
use crate::model::Color;
use crate::print::PrintItem;
use std::sync::Arc;

/// What the chart is drawn as in Office.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeKind {
    /// Bars (`horizontal`: bars lie down), side by side or stacked.
    Bar { horizontal: bool, stacked: bool },
    Line,
    Area { stacked: bool },
    Pie,
}

/// A series of a native chart: one value per category (none: a gap).
#[derive(Debug, Clone, PartialEq)]
pub struct NativeSeries {
    pub name: String,
    pub color: Color,
    pub values: Vec<Option<f64>>,
    /// Pie charts: the color of each section.
    pub point_colors: Vec<Color>,
}

/// A chart's data and look, enough to write it as an Office chart.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeChart {
    pub kind: NativeKind,
    pub title: Option<String>,
    pub legend: Option<Edge>,
    pub categories: Vec<String>,
    pub series: Vec<NativeSeries>,
    pub category_title: Option<String>,
    pub value_title: Option<String>,
    pub value_min: Option<f64>,
    pub value_max: Option<f64>,
    /// Number format of the values (an Excel format code), `General` when none.
    pub number_format: Option<String>,
    pub show_labels: bool,
    /// Line charts: draw the line and the markers.
    pub show_lines: bool,
    pub show_shapes: bool,
    /// The font of the chart's text and the size of its title.
    pub font_name: String,
    pub font_size: f32,
    pub title_size: f32,
    pub title_bold: bool,
}

/// What a chart tells about itself: attached to the items that draw it as a
/// [`PrintItem::Chart`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChartMeta {
    /// Its description (`hyperlinkTooltipExpression`, `alt=` in `.ferro` templates).
    pub alt: Option<String>,
    /// Its title, when it has one.
    pub title: Option<String>,
    /// Its data as a native chart, when the kind of chart can be one.
    pub native: Option<NativeChart>,
}

impl ChartMeta {
    /// The chart in words: its description, else its title, else its subtitle-less kind.
    pub fn description(&self) -> Option<&str> {
        self.alt.as_deref().or(self.title.as_deref()).map(str::trim).filter(|s| !s.is_empty())
    }
}

/// The first chart description among `items` (a chart's items start with it).
pub fn find(items: &[PrintItem]) -> Option<&Arc<ChartMeta>> {
    for item in items {
        match item {
            PrintItem::Chart(meta) => return Some(meta),
            PrintItem::Group(inner) | PrintItem::Paragraphs(_, inner) | PrintItem::Transform(_, inner) => {
                if let Some(meta) = find(inner) {
                    return Some(meta);
                }
            }
            _ => {}
        }
    }
    None
}

/// What `ch` says about itself, given its data and the texts it is drawn with.
pub(crate) fn meta(ch: &ChartElement, data: &DataState, texts: &ChartTexts) -> ChartMeta {
    let clean = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    ChartMeta { alt: clean(&texts.alt), title: clean(&texts.title), native: native(ch, data, texts) }
}

fn native(ch: &ChartElement, data: &DataState, texts: &ChartTexts) -> Option<NativeChart> {
    let text = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let mut out = NativeChart {
        kind: NativeKind::Pie,
        title: text(&texts.title),
        legend: ch.show_legend.then_some(ch.legend_position),
        categories: Vec::new(),
        series: Vec::new(),
        category_title: text(&texts.category_label),
        value_title: text(&texts.value_label),
        value_min: texts.value_min,
        value_max: texts.value_max,
        number_format: ch.value_format.clone().filter(|f| !f.trim().is_empty()),
        show_labels: ch.show_labels,
        show_lines: ch.show_lines,
        show_shapes: ch.show_shapes,
        font_name: ch.font.name.clone(),
        font_size: ch.font.size,
        title_size: ch.title_font.size,
        title_bold: ch.title_font.bold,
    };
    if ch.kind.is_pie() && ch.dataset.kind == DataKind::Pie {
        let shown: Vec<usize> = (0..data.pie.len()).filter(|&i| data.pie[i].1 > 0.0).collect();
        if shown.is_empty() {
            return None;
        }
        let colors = shown.iter().map(|&i| series_color(&ch.series_colors, super::pie::color_index(ch, data, i))).collect();
        out.categories = shown.iter().map(|&i| data.pie[i].0.clone()).collect();
        out.series.push(NativeSeries {
            name: out.title.clone().unwrap_or_default(),
            color: series_color(&ch.series_colors, 0),
            values: shown.iter().map(|&i| Some(data.pie[i].1)).collect(),
            point_colors: colors,
        });
        return Some(out);
    }
    if ch.dataset.kind != DataKind::Category || data.series.is_empty() || data.categories.is_empty() {
        return None;
    }
    out.kind = match ch.kind {
        ChartKind::Bar | ChartKind::Bar3D => NativeKind::Bar { horizontal: ch.horizontal, stacked: false },
        ChartKind::StackedBar | ChartKind::StackedBar3D => NativeKind::Bar { horizontal: ch.horizontal, stacked: true },
        ChartKind::Line => NativeKind::Line,
        ChartKind::Area => NativeKind::Area { stacked: false },
        ChartKind::StackedArea => NativeKind::Area { stacked: true },
        _ => return None,
    };
    out.categories = data.categories.clone();
    for (s, name) in data.series.iter().enumerate() {
        out.series.push(NativeSeries {
            name: name.clone(),
            color: series_color(&ch.series_colors, s),
            values: (0..data.categories.len()).map(|c| data.values.get(&(s, c)).copied()).collect(),
            point_colors: Vec::new(),
        });
    }
    Some(out)
}
