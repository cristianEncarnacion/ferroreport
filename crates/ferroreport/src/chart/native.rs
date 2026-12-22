//! A chart as data, for the exporters that can hand it to Office as a native chart (Word,
//! PowerPoint and Excel draw bar, line, area and pie charts from their data and let people
//! edit it), and what a chart says about itself in words (its description in tagged PDFs and
//! in the alternative text of Office pictures).
//!
//! The data travels with the chart's items as a [`PrintItem::Link`] that is no link
//! ([`META`], as [`crate::print::PAGE_SIZE`] is the size of a page): no public type changes.
//! Native charts are opt-in (report property `ferroreport.export.charts.native`), because
//! JasperReports exports charts as pictures.
//!
//! @author Cristian Encarnacion

use super::{series_color, ChartElement, ChartKind, ChartTexts, DataKind, DataState, Edge};
use crate::model::Color;
use crate::print::{LinkInfo, PrintItem};
use serde_json::{json, Value};
use std::sync::Arc;

/// The `anchor` of the [`PrintItem::Link`] that carries a chart's description: its `tooltip` is
/// the [`ChartMeta`] as JSON, its box the chart's. It is the first of the chart's items.
pub(crate) const META: &str = "\u{0}ChartMeta";

/// Report property: charts are written as native Office charts in Word, PowerPoint and Excel,
/// not as pictures.
pub(crate) const NATIVE_PROPERTY: &str = "ferroreport.export.charts.native";

/// What the chart is drawn as in Office.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativeKind {
    /// Bars (`horizontal`: bars lie down), side by side or stacked.
    Bar {
        horizontal: bool,
        stacked: bool,
    },
    Line,
    Area {
        stacked: bool,
    },
    Pie,
}

/// A series of a native chart: one value per category (none: a gap).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NativeSeries {
    pub name: String,
    pub color: Color,
    pub values: Vec<Option<f64>>,
    /// Pie charts: the color of each section.
    pub point_colors: Vec<Color>,
}

/// A chart's data and look, enough to write it as an Office chart.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NativeChart {
    pub kind: NativeKind,
    pub title: Option<String>,
    pub subtitle: Option<String>,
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
    pub title_color: Color,
    pub subtitle_size: f32,
    pub subtitle_color: Color,
    pub legend_color: Color,
    pub back: Option<Color>,
    pub plot_back: Option<Color>,
}

/// What a chart tells about itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChartMeta {
    /// Its description (`hyperlinkTooltipExpression`, `alt="..."` in `.ferro` templates).
    pub alt: Option<String>,
    /// Its title, when it has one.
    pub title: Option<String>,
    /// Its data as a native chart, when the template asks for them and the chart can be one.
    pub native: Option<NativeChart>,
}

impl ChartMeta {
    /// The chart in words: its description, else its title.
    pub fn description(&self) -> Option<&str> {
        self.alt.as_deref().or(self.title.as_deref()).map(str::trim).filter(|s| !s.is_empty())
    }
}

fn color_json(c: Color) -> Value {
    json!([c.r, c.g, c.b])
}

fn color_of(v: &Value) -> Option<Color> {
    let a = v.as_array()?;
    let b = |i: usize| a.get(i).and_then(Value::as_u64).map(|n| n as u8);
    Some(Color { r: b(0)?, g: b(1)?, b: b(2)? })
}

fn edge_name(e: Edge) -> &'static str {
    match e {
        Edge::Top => "t",
        Edge::Bottom => "b",
        Edge::Left => "l",
        Edge::Right => "r",
    }
}

fn edge_of(s: &str) -> Option<Edge> {
    Some(match s {
        "t" => Edge::Top,
        "b" => Edge::Bottom,
        "l" => Edge::Left,
        "r" => Edge::Right,
        _ => return None,
    })
}

impl NativeChart {
    fn to_json(&self) -> Value {
        let kind = match self.kind {
            NativeKind::Bar { horizontal, stacked } => json!(["bar", horizontal, stacked]),
            NativeKind::Line => json!(["line"]),
            NativeKind::Area { stacked } => json!(["area", stacked]),
            NativeKind::Pie => json!(["pie"]),
        };
        json!({
            "kind": kind, "title": self.title, "subtitle": self.subtitle,
            "legend": self.legend.map(edge_name), "categories": self.categories,
            "series": self.series.iter().map(|s| json!({
                "name": s.name, "color": color_json(s.color), "values": s.values,
                "points": s.point_colors.iter().map(|c| color_json(*c)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "categoryTitle": self.category_title, "valueTitle": self.value_title,
            "min": self.value_min, "max": self.value_max, "format": self.number_format,
            "labels": self.show_labels, "lines": self.show_lines, "shapes": self.show_shapes,
            "font": self.font_name, "size": self.font_size, "titleSize": self.title_size,
            "titleBold": self.title_bold, "titleColor": color_json(self.title_color),
            "subtitleSize": self.subtitle_size, "subtitleColor": color_json(self.subtitle_color),
            "legendColor": color_json(self.legend_color),
            "back": self.back.map(color_json), "plotBack": self.plot_back.map(color_json),
        })
    }

    fn from_json(j: &Value) -> Option<NativeChart> {
        let text = |k: &str| j[k].as_str().map(str::to_string);
        let num = |k: &str| j[k].as_f64();
        let flag = |k: &str| j[k].as_bool().unwrap_or(false);
        let k = j["kind"].as_array()?;
        let b = |i: usize| k.get(i).and_then(Value::as_bool).unwrap_or(false);
        let kind = match k.first()?.as_str()? {
            "bar" => NativeKind::Bar { horizontal: b(1), stacked: b(2) },
            "line" => NativeKind::Line,
            "area" => NativeKind::Area { stacked: b(1) },
            "pie" => NativeKind::Pie,
            _ => return None,
        };
        let series = j["series"]
            .as_array()?
            .iter()
            .map(|s| {
                Some(NativeSeries {
                    name: s["name"].as_str()?.to_string(),
                    color: color_of(&s["color"])?,
                    values: s["values"].as_array()?.iter().map(Value::as_f64).collect(),
                    point_colors: s["points"].as_array()?.iter().filter_map(color_of).collect(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(NativeChart {
            kind,
            title: text("title"),
            subtitle: text("subtitle"),
            legend: j["legend"].as_str().and_then(edge_of),
            categories: j["categories"].as_array()?.iter().filter_map(|c| c.as_str().map(str::to_string)).collect(),
            series,
            category_title: text("categoryTitle"),
            value_title: text("valueTitle"),
            value_min: num("min"),
            value_max: num("max"),
            number_format: text("format"),
            show_labels: flag("labels"),
            show_lines: flag("lines"),
            show_shapes: flag("shapes"),
            font_name: text("font")?,
            font_size: num("size")? as f32,
            title_size: num("titleSize")? as f32,
            title_bold: flag("titleBold"),
            title_color: color_of(&j["titleColor"])?,
            subtitle_size: num("subtitleSize")? as f32,
            subtitle_color: color_of(&j["subtitleColor"])?,
            legend_color: color_of(&j["legendColor"])?,
            back: color_of(&j["back"]),
            plot_back: color_of(&j["plotBack"]),
        })
    }
}

impl ChartMeta {
    fn to_json(&self) -> String {
        json!({ "alt": self.alt, "title": self.title, "native": self.native.as_ref().map(NativeChart::to_json) }).to_string()
    }

    fn from_json(s: &str) -> Option<ChartMeta> {
        let j: Value = serde_json::from_str(s).ok()?;
        Some(ChartMeta {
            alt: j["alt"].as_str().map(str::to_string),
            title: j["title"].as_str().map(str::to_string),
            native: NativeChart::from_json(&j["native"]),
        })
    }
}

/// The item that carries `meta` for a chart in the box `x, y, w, h`.
pub(crate) fn marker(meta: &ChartMeta, x: f32, y: f32, w: f32, h: f32) -> PrintItem {
    PrintItem::Link(Arc::new(LinkInfo {
        x,
        y,
        w,
        h,
        target: None,
        tooltip: Some(meta.to_json()),
        anchor: Some(META.to_string()),
        bookmark: 0,
    }))
}

/// Whether a link is a chart's description ([`META`]) rather than a link.
pub(crate) fn is_marker(info: &LinkInfo) -> bool {
    info.anchor.as_deref() == Some(META)
}

/// The first chart description among `items` (a chart's items start with it).
pub(crate) fn find(items: &[PrintItem]) -> Option<ChartMeta> {
    for item in items {
        match item {
            PrintItem::Link(info) if is_marker(info) => return info.tooltip.as_deref().and_then(ChartMeta::from_json),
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

/// What `ch` says about itself, given its data and the texts it is drawn with. `alt` is its
/// evaluated description.
pub(crate) fn meta(ch: &ChartElement, data: &DataState, texts: &ChartTexts, alt: Option<&str>, currency: &str) -> ChartMeta {
    let clean = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let native = if super::settings(ch).native { native(ch, data, texts, currency) } else { None };
    ChartMeta { alt: clean(alt), title: clean(texts.title.as_deref()), native }
}

/// The Excel format code of a chart's Java value pattern, `None` for the general one. A
/// scientific pattern is left to Excel's General.
fn excel_format(pattern: Option<&str>, currency: &str) -> Option<String> {
    let pattern = pattern.map(str::trim).filter(|p| !p.is_empty() && !p.contains('E'))?;
    Some(crate::office::excel_number_format(pattern, Some(currency)))
}

fn native(ch: &ChartElement, data: &DataState, texts: &ChartTexts, currency: &str) -> Option<NativeChart> {
    let text = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    // What Office's charts cannot say stays a picture: the chart theme, labels written by a
    // format, the legend's background.
    if super::settings(ch).theme.is_some()
        || ch.label_format.is_some()
        || ch.legend_label_format.is_some()
        || ch.legend_back.is_some()
    {
        return None;
    }
    let mut out = NativeChart {
        kind: NativeKind::Pie,
        title: text(&texts.title),
        subtitle: text(&texts.subtitle),
        legend: ch.show_legend.then_some(ch.legend_position),
        categories: Vec::new(),
        series: Vec::new(),
        category_title: text(&texts.category_label),
        value_title: text(&texts.value_label),
        value_min: texts.value_min,
        value_max: texts.value_max,
        number_format: excel_format(ch.value_format.as_deref(), currency).or_else(|| default_format(ch, data)),
        show_labels: ch.show_labels,
        show_lines: ch.show_lines,
        show_shapes: ch.show_shapes,
        font_name: ch.font.name.clone(),
        font_size: ch.font.size,
        title_size: ch.title_font.size,
        title_bold: ch.title_font.bold,
        title_color: ch.title_color,
        subtitle_size: ch.subtitle_font.size,
        subtitle_color: ch.subtitle_color,
        legend_color: ch.legend_color,
        back: ch.backcolor,
        plot_back: ch.plot_backcolor,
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

/// The format of the value axis when the template gives none: the picture groups thousands and
/// shows decimals only when the values need them.
fn default_format(ch: &ChartElement, data: &DataState) -> Option<String> {
    if ch.kind.is_pie() {
        return None;
    }
    let values = data.values.values().copied();
    let whole = values.clone().all(|v| v.fract() == 0.0);
    let big = values.fold(0.0_f64, |m, v| m.max(v.abs())) >= 10.0;
    Some(if whole || big { "#,##0" } else { "#,##0.00" }.to_string())
}
