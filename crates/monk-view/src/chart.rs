//! Charts drawn as SVG in Rust (docs/adr/0031): bar, stacked, line, area,
//! pie, donut, scatter, stat tiles and timelines, from
//! [`monk_vault::chart::ChartData`].
//!
//! The output is plain drawing: `svg`, `g`, `rect`, `path`, `line`,
//! `circle`, `text`, `title` and `desc`, every piece of text escaped, no
//! script, no links, no reference to anything outside the document. The
//! layout is deterministic (same data, same bytes), so tests can compare
//! it and the app can cache it. Colours are classes set by a `<style>`
//! inside the SVG, from a [`Scheme`]: an SVG shown as an `<img>` cannot
//! read the page's CSS variables, but its own stylesheet can follow the
//! system's light or dark mode, as the app's own stylesheet does.

use std::fmt::Write as _;

use monk_vault::chart::{ChartData, ChartKind, format_number};

/// Colours for a chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    /// Labels and values.
    pub text: String,
    /// Axis captions and tick labels.
    pub muted: String,
    /// Grid lines and axes.
    pub grid: String,
    /// Tile backgrounds.
    pub surface: String,
    /// One colour per series, used in turn.
    pub series: Vec<String>,
}

impl Palette {
    /// For a light page.
    pub fn light() -> Palette {
        Palette {
            text: "#1f2328".into(),
            muted: "#59636e".into(),
            grid: "#d1d9e0".into(),
            surface: "#f6f8fa".into(),
            series: [
                "#4e79a7", "#f28e2b", "#59a14f", "#e15759", "#76b7b2", "#b07aa1", "#edc948",
                "#9c755f",
            ]
            .map(String::from)
            .to_vec(),
        }
    }

    /// For a dark page.
    pub fn dark() -> Palette {
        Palette {
            text: "#e6edf3".into(),
            muted: "#9198a1".into(),
            grid: "#3d444d".into(),
            surface: "#151b23".into(),
            series: [
                "#79a8d8", "#ffa94d", "#8cd17d", "#ff7b7b", "#86d4cf", "#d4a6c8", "#f1ce63",
                "#c9a37e",
            ]
            .map(String::from)
            .to_vec(),
        }
    }

    /// The CSS rules that colour a chart's classes.
    fn rules(&self) -> String {
        let mut out = format!(
            ".tx{{fill:{}}}.mu{{fill:{}}}.gr{{stroke:{}}}.sf{{fill:{};stroke:{}}}.sep{{stroke:{}}}",
            safe_color(&self.text),
            safe_color(&self.muted),
            safe_color(&self.grid),
            safe_color(&self.surface),
            safe_color(&self.grid),
            safe_color(&self.surface),
        );
        for i in 0..SERIES_COLOURS {
            let c = self
                .series
                .get(i % self.series.len().max(1))
                .map_or("#888888", |c| safe_color(c));
            let _ = write!(out, ".f{i}{{fill:{c}}}.k{i}{{stroke:{c}}}");
        }
        out
    }
}

/// Series colours a chart cycles through.
const SERIES_COLOURS: usize = 8;

fn series_class(i: usize) -> usize {
    i % SERIES_COLOURS
}

/// Which colours a chart is drawn in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scheme {
    /// One palette.
    Fixed(Palette),
    /// Light, and dark when the system asks for it
    /// (`prefers-color-scheme`), like the app's "System" mode.
    System,
}

impl Scheme {
    /// Light, dark, or the system's.
    pub fn from_mode(dark: Option<bool>) -> Scheme {
        match dark {
            Some(true) => Scheme::Fixed(Palette::dark()),
            Some(false) => Scheme::Fixed(Palette::light()),
            None => Scheme::System,
        }
    }

    fn style(&self) -> String {
        match self {
            Scheme::Fixed(p) => p.rules(),
            Scheme::System => format!(
                "{}@media (prefers-color-scheme: dark){{{}}}",
                Palette::light().rules(),
                Palette::dark().rules()
            ),
        }
    }
}

/// A colour fit for an attribute: `#rgb`/`#rrggbb`, else grey.
fn safe_color(c: &str) -> &str {
    let hex = c.strip_prefix('#').unwrap_or("");
    if matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        c
    } else {
        "#888888"
    }
}

/// Width of every chart, in SVG units; it scales to its box.
pub const WIDTH: f64 = 640.0;
const FONT: &str = "system-ui, -apple-system, Segoe UI, sans-serif";

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            // Control characters are not allowed in XML.
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Text cut to about `px` wide at `size`, with an ellipsis.
fn fit(s: &str, px: f64, size: f64) -> String {
    let max = ((px / (size * 0.58)).floor() as usize).max(1);
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

fn text_width(s: &str, size: f64) -> f64 {
    s.chars().count() as f64 * size * 0.58
}

fn n(v: f64) -> String {
    // One decimal is plenty for a drawing, and keeps the output stable.
    let r = (v * 10.0).round() / 10.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r:.1}")
    }
}

/// A short tick label: `1.5k`, `2M`, `0.25`.
fn tick_label(v: f64) -> String {
    let a = v.abs();
    let (d, suffix) = if a >= 1e9 {
        (1e9, "B")
    } else if a >= 1e6 {
        (1e6, "M")
    } else if a >= 1e4 {
        (1e3, "k")
    } else {
        (1.0, "")
    };
    let x = v / d;
    let s = if (x.fract()).abs() < 1e-9 {
        format!("{}", x.round() as i64)
    } else {
        let s = format!("{x:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    format!("{s}{suffix}")
}

/// Round axis ticks from `lo` to `hi`: about `count` of them, at 1, 2 or 5
/// times a power of ten.
pub fn nice_ticks(lo: f64, hi: f64, count: usize) -> Vec<f64> {
    ticks_with(lo, hi, count, false)
}

/// [`nice_ticks`], with whole steps only when `whole` (counts).
fn ticks_with(lo: f64, hi: f64, count: usize, whole: bool) -> Vec<f64> {
    let (lo, hi) = if hi > lo {
        (lo, hi)
    } else if hi == lo {
        if lo == 0.0 {
            (0.0, 1.0)
        } else {
            (lo.min(0.0), lo.max(0.0))
        }
    } else {
        (hi, lo)
    };
    let (lo, hi) = if hi == lo {
        (lo - 1.0, hi + 1.0)
    } else {
        (lo, hi)
    };
    let raw = (hi - lo) / count.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * mag)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * mag);
    let step = if whole { step.max(1.0) } else { step };
    let start = (lo / step).floor() * step;
    let mut out = Vec::new();
    let mut t = start;
    while t <= hi + step * 1e-9 {
        out.push(if t.abs() < step * 1e-9 { 0.0 } else { t });
        t += step;
        if out.len() > 50 {
            break;
        }
    }
    if out.last().is_some_and(|l| *l < hi - step * 1e-9) {
        out.push(t);
    }
    out
}

/// Draw `data` as an SVG document.
pub fn svg(data: &ChartData, scheme: &Scheme) -> String {
    let mut c = Canvas::new(scheme, data);
    if data.is_empty() {
        c.empty();
    } else {
        match data.kind {
            ChartKind::Bar | ChartKind::Stacked | ChartKind::Line | ChartKind::Area => c.axes(),
            ChartKind::Pie | ChartKind::Donut => c.pie(),
            ChartKind::Scatter => c.scatter(),
            ChartKind::Stat => c.stats(),
            ChartKind::Timeline => c.timeline(),
        }
    }
    c.finish()
}

/// What the chart says, in a sentence or two: its `<desc>`, for screen
/// readers and for anyone reading the file.
pub fn describe(data: &ChartData) -> String {
    let what = match data.kind {
        ChartKind::Bar => "Bar chart",
        ChartKind::Stacked => "Stacked bar chart",
        ChartKind::Line => "Line chart",
        ChartKind::Area => "Area chart",
        ChartKind::Pie => "Pie chart",
        ChartKind::Donut => "Donut chart",
        ChartKind::Scatter => "Scatter chart",
        ChartKind::Stat => "Figures",
        ChartKind::Timeline => "Timeline",
    };
    let mut parts: Vec<String> = Vec::new();
    match data.kind {
        ChartKind::Stat => {
            for s in &data.stats {
                parts.push(format!(
                    "{} {}",
                    s.label,
                    s.value.map(format_number).unwrap_or_else(|| "none".into())
                ));
            }
        }
        ChartKind::Timeline => {
            for e in data.events.iter().take(12) {
                parts.push(format!("{} {}", e.date, e.label));
            }
        }
        ChartKind::Scatter => {
            parts.push(format!(
                "{} points, {} against {}",
                data.points.len(),
                data.y_label,
                data.x_label
            ));
        }
        _ => {
            for (i, cat) in data.categories.iter().enumerate().take(12) {
                let vals: Vec<String> = data
                    .series
                    .iter()
                    .filter_map(|s| s.values[i].map(|v| (s, v)))
                    .map(|(s, v)| {
                        if data.series.len() > 1 {
                            format!("{} {}", s.name, format_number(v))
                        } else {
                            format_number(v)
                        }
                    })
                    .collect();
                parts.push(format!("{cat}: {}", vals.join(", ")));
            }
        }
    }
    let of = match data.kind {
        ChartKind::Stat | ChartKind::Timeline | ChartKind::Scatter => String::new(),
        _ => format!(" of {} by {}", data.y_label, data.x_label),
    };
    let more = match data.kind {
        ChartKind::Timeline if data.events.len() > 12 => "; and more",
        ChartKind::Bar | ChartKind::Stacked | ChartKind::Line | ChartKind::Area
            if data.categories.len() > 12 =>
        {
            "; and more"
        }
        _ => "",
    };
    format!("{what}{of}. {}{more}.", parts.join("; "))
}

struct Canvas<'a> {
    scheme: &'a Scheme,
    data: &'a ChartData,
    body: String,
    height: f64,
    top: f64,
}

impl<'a> Canvas<'a> {
    fn new(scheme: &'a Scheme, data: &'a ChartData) -> Canvas<'a> {
        let mut c = Canvas {
            scheme,
            data,
            body: String::new(),
            height: 320.0,
            top: 8.0,
        };
        if let Some(t) = &data.title {
            c.text(0.0, 18.0, &fit(t, WIDTH, 15.0), 15.0, "tx", "start", "600");
            c.top = 30.0;
        }
        c
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: f64, y: f64, s: &str, size: f64, fill: &str, anchor: &str, weight: &str) {
        let weight = if weight == "400" {
            String::new()
        } else {
            format!(" font-weight=\"{weight}\"")
        };
        let _ = writeln!(
            self.body,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" class=\"{fill}\" text-anchor=\"{anchor}\"{weight}>{}</text>",
            n(x),
            n(y),
            n(size),
            esc(s)
        );
    }

    fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, stroke: &str, dashed: bool) {
        let dash = if dashed {
            " stroke-dasharray=\"3 3\""
        } else {
            ""
        };
        let _ = writeln!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" class=\"{stroke}\" stroke-width=\"1\"{dash}/>",
            n(x1),
            n(y1),
            n(x2),
            n(y2)
        );
    }

    fn legend(&mut self, y: f64) -> f64 {
        let names: Vec<String> = self.data.series.iter().map(|s| s.name.clone()).collect();
        if names.len() < 2 {
            return 0.0;
        }
        let mut x = 0.0;
        let mut row = 0.0;
        for (i, name) in names.iter().enumerate() {
            let label = fit(if name.is_empty() { "None" } else { name }, 140.0, 12.0);
            let w = 18.0 + text_width(&label, 12.0) + 14.0;
            if x + w > WIDTH && x > 0.0 {
                x = 0.0;
                row += 18.0;
            }
            let color = series_class(i);
            let _ = writeln!(
                self.body,
                "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"10\" rx=\"2\" class=\"f{color}\"/>",
                n(x),
                n(y + row - 9.0)
            );
            self.text(x + 15.0, y + row, &label, 12.0, "mu", "start", "400");
            x += w;
        }
        row + 20.0
    }

    fn empty(&mut self) {
        self.height = 120.0;
        let _ = writeln!(
            self.body,
            "<rect x=\"0.5\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\" fill=\"none\" class=\"gr\" stroke-dasharray=\"4 4\"/>",
            n(self.top + 0.5),
            n(WIDTH - 1.0),
            n(self.height - self.top - 1.0)
        );
        let mid = self.top + (self.height - self.top) / 2.0 + 5.0;
        self.text(WIDTH / 2.0, mid, "No data", 13.0, "mu", "middle", "400");
    }

    /// Bar, stacked, line and area: categories along the bottom, numbers up
    /// the side.
    fn axes(&mut self) {
        let d = self.data;
        let stacked = d.kind == ChartKind::Stacked;
        let ncat = d.categories.len();
        let legend = self.legend(self.top + 12.0);
        let top = self.top + legend + 18.0;
        let bottom = self.height - 42.0;

        let mut lo: f64 = 0.0;
        let mut hi: f64 = 0.0;
        for i in 0..ncat {
            if stacked {
                let (mut pos, mut neg) = (0.0, 0.0);
                for s in &d.series {
                    let v = s.values[i].unwrap_or(0.0);
                    if v >= 0.0 { pos += v } else { neg += v }
                }
                hi = hi.max(pos);
                lo = lo.min(neg);
            } else {
                for s in &d.series {
                    if let Some(v) = s.values[i] {
                        hi = hi.max(v);
                        lo = lo.min(v);
                    }
                }
            }
        }
        let whole = d
            .series
            .iter()
            .flat_map(|s| s.values.iter().flatten())
            .all(|v| v.fract() == 0.0);
        let ticks = ticks_with(lo, hi, 5, whole);
        let (t0, t1) = (ticks[0], *ticks.last().unwrap_or(&1.0));
        let label_w = ticks
            .iter()
            .map(|t| text_width(&tick_label(*t), 11.0))
            .fold(0.0, f64::max);
        let left = (label_w + 12.0).max(28.0);
        let right = WIDTH - 8.0;
        let y_of = |v: f64| bottom - (v - t0) / (t1 - t0) * (bottom - top);
        for t in &ticks {
            let y = y_of(*t);
            self.line(left, y, right, y, "gr", *t != 0.0);
            self.text(
                left - 6.0,
                y + 4.0,
                &tick_label(*t),
                11.0,
                "mu",
                "end",
                "400",
            );
        }
        // The y caption, above the ticks.
        self.text(
            0.0,
            top - 8.0,
            &fit(&d.y_label, 300.0, 11.0),
            11.0,
            "mu",
            "start",
            "400",
        );

        let band = (right - left) / ncat.max(1) as f64;
        let x_mid = |i: usize| left + band * (i as f64 + 0.5);
        // Category labels: every k-th, so they do not overlap.
        let widest = d
            .categories
            .iter()
            .map(|c| text_width(c, 11.0))
            .fold(0.0, f64::max)
            .min(120.0);
        let every = ((widest + 8.0) / band).ceil().max(1.0) as usize;
        for (i, cat) in d.categories.iter().enumerate() {
            if i % every != 0 {
                continue;
            }
            let label = fit(cat, band * every as f64 - 4.0, 11.0);
            self.text(x_mid(i), bottom + 16.0, &label, 11.0, "mu", "middle", "400");
        }
        if !d.x_label.is_empty() {
            self.text(
                (left + right) / 2.0,
                self.height - 6.0,
                &fit(&d.x_label, 300.0, 11.0),
                11.0,
                "mu",
                "middle",
                "400",
            );
        }

        let zero = y_of(0.0f64.clamp(t0, t1));
        match d.kind {
            ChartKind::Bar | ChartKind::Stacked => {
                let inner = band * 0.78;
                let nser = d.series.len().max(1);
                let mut pos_acc = vec![0.0; ncat];
                let mut neg_acc = vec![0.0; ncat];
                for (si, s) in d.series.iter().enumerate() {
                    let color = series_class(si);
                    let _ = writeln!(self.body, "<g class=\"f{color}\">");
                    for (i, v) in s.values.iter().enumerate() {
                        let Some(v) = v.filter(|v| *v != 0.0) else {
                            continue;
                        };
                        let (x, w, y0, y1) = if stacked {
                            let base = if v >= 0.0 { pos_acc[i] } else { neg_acc[i] };
                            let end = base + v;
                            if v >= 0.0 {
                                pos_acc[i] = end
                            } else {
                                neg_acc[i] = end
                            }
                            (x_mid(i) - inner / 2.0, inner, y_of(base), y_of(end))
                        } else {
                            let w = inner / nser as f64;
                            (x_mid(i) - inner / 2.0 + w * si as f64, w, zero, y_of(v))
                        };
                        let (y, h) = if y1 < y0 {
                            (y1, y0 - y1)
                        } else {
                            (y0, y1 - y0)
                        };
                        let title = if nser > 1 {
                            format!("{} · {}: {}", d.categories[i], s.name, format_number(v))
                        } else {
                            format!("{}: {}", d.categories[i], format_number(v))
                        };
                        let _ = writeln!(
                            self.body,
                            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"1.5\"><title>{}</title></rect>",
                            n(x + 0.5),
                            n(y),
                            n((w - 1.0).max(1.0)),
                            n(h.max(0.5)),
                            esc(&title)
                        );
                    }
                    self.body.push_str("</g>\n");
                }
            }
            _ => {
                for (si, s) in d.series.iter().enumerate() {
                    let color = series_class(si);
                    let pts: Vec<(f64, f64)> = s
                        .values
                        .iter()
                        .enumerate()
                        .filter_map(|(i, v)| v.map(|v| (x_mid(i), y_of(v))))
                        .collect();
                    if pts.is_empty() {
                        continue;
                    }
                    let path: String = pts
                        .iter()
                        .enumerate()
                        .map(|(i, (x, y))| {
                            format!("{}{} {}", if i == 0 { "M" } else { " L" }, n(*x), n(*y))
                        })
                        .collect();
                    if d.kind == ChartKind::Area {
                        let (fx, lx) = (pts[0].0, pts[pts.len() - 1].0);
                        let _ = writeln!(
                            self.body,
                            "<path d=\"{path} L{} {} L{} {} Z\" class=\"f{color}\" fill-opacity=\"0.22\" stroke=\"none\"/>",
                            n(lx),
                            n(zero),
                            n(fx),
                            n(zero)
                        );
                    }
                    let _ = writeln!(
                        self.body,
                        "<path d=\"{path}\" fill=\"none\" class=\"k{color}\" stroke-width=\"2\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>"
                    );
                    if pts.len() <= 60 {
                        let _ = writeln!(self.body, "<g class=\"f{color}\">");
                        for (i, v) in s.values.iter().enumerate() {
                            let Some(v) = *v else { continue };
                            let _ = writeln!(
                                self.body,
                                "<circle cx=\"{}\" cy=\"{}\" r=\"3\"><title>{}</title></circle>",
                                n(x_mid(i)),
                                n(y_of(v)),
                                esc(&format!("{}: {}", d.categories[i], format_number(v)))
                            );
                        }
                        self.body.push_str("</g>\n");
                    }
                }
            }
        }
        self.line(left, zero, right, zero, "gr", false);
    }

    fn pie(&mut self) {
        let d = self.data;
        let values: Vec<f64> = d
            .series
            .first()
            .map(|s| s.values.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect())
            .unwrap_or_default();
        let total: f64 = values.iter().sum();
        let rows = values.len() as f64;
        self.height = (self.top + 24.0 + (rows * 22.0)).max(self.top + 240.0);
        let r = ((self.height - self.top - 24.0) / 2.0).min(120.0);
        let (cx, cy) = (r + 16.0, self.top + 12.0 + r);
        if total <= 0.0 {
            self.empty();
            return;
        }
        let hole = if d.kind == ChartKind::Donut {
            r * 0.58
        } else {
            0.0
        };
        let mut angle = -std::f64::consts::FRAC_PI_2;
        for (i, v) in values.iter().enumerate() {
            if *v <= 0.0 {
                continue;
            }
            let color = series_class(i);
            let title = esc(&format!(
                "{}: {} ({}%)",
                d.categories[i],
                format_number(*v),
                format_number((v / total * 1000.0).round() / 10.0)
            ));
            let sweep = v / total * std::f64::consts::TAU;
            if sweep >= std::f64::consts::TAU - 1e-9 {
                let _ = writeln!(
                    self.body,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" class=\"f{color}\"><title>{title}</title></circle>",
                    n(cx),
                    n(cy),
                    n(r)
                );
            } else {
                let (a0, a1) = (angle, angle + sweep);
                let large = i32::from(sweep > std::f64::consts::PI);
                let p = |rad: f64, a: f64| (cx + rad * a.cos(), cy + rad * a.sin());
                let (x0, y0) = p(r, a0);
                let (x1, y1) = p(r, a1);
                let path = if hole > 0.0 {
                    let (x2, y2) = p(hole, a1);
                    let (x3, y3) = p(hole, a0);
                    format!(
                        "M{} {} A{} {} 0 {large} 1 {} {} L{} {} A{} {} 0 {large} 0 {} {} Z",
                        n(x0),
                        n(y0),
                        n(r),
                        n(r),
                        n(x1),
                        n(y1),
                        n(x2),
                        n(y2),
                        n(hole),
                        n(hole),
                        n(x3),
                        n(y3)
                    )
                } else {
                    format!(
                        "M{} {} L{} {} A{} {} 0 {large} 1 {} {} Z",
                        n(cx),
                        n(cy),
                        n(x0),
                        n(y0),
                        n(r),
                        n(r),
                        n(x1),
                        n(y1)
                    )
                };
                let _ = writeln!(
                    self.body,
                    "<path d=\"{path}\" class=\"f{color}\" stroke-width=\"1\"><title>{title}</title></path>"
                );
            }
            angle += sweep;
        }
        if hole > 0.0 {
            self.text(
                cx,
                cy + 4.0,
                &format_number(total),
                20.0,
                "tx",
                "middle",
                "600",
            );
            self.text(
                cx,
                cy + 22.0,
                &fit(&d.y_label, hole * 1.6, 11.0),
                11.0,
                "mu",
                "middle",
                "400",
            );
        }
        // The legend: label, value and share.
        let lx = cx + r + 32.0;
        for (i, v) in values.iter().enumerate() {
            let y = self.top + 24.0 + i as f64 * 22.0;
            let color = series_class(i);
            let _ = writeln!(
                self.body,
                "<rect x=\"{}\" y=\"{}\" width=\"12\" height=\"12\" rx=\"2\" class=\"f{color}\"/>",
                n(lx),
                n(y - 10.0)
            );
            let share = format!(
                "{} · {}%",
                format_number(*v),
                format_number((v / total * 1000.0).round() / 10.0)
            );
            let room = WIDTH - lx - 20.0 - text_width(&share, 12.0) - 12.0;
            self.text(
                lx + 18.0,
                y,
                &fit(&d.categories[i], room, 12.0),
                12.0,
                "tx",
                "start",
                "400",
            );
            self.text(WIDTH - 4.0, y, &share, 12.0, "mu", "end", "400");
        }
    }

    fn scatter(&mut self) {
        let d = self.data;
        let legend = self.legend(self.top + 12.0);
        let top = self.top + legend + 10.0;
        let bottom = self.height - 42.0;
        let (mut xlo, mut xhi, mut ylo, mut yhi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in &d.points {
            xlo = xlo.min(p.x);
            xhi = xhi.max(p.x);
            ylo = ylo.min(p.y);
            yhi = yhi.max(p.y);
        }
        let xt = nice_ticks(xlo, xhi, 6);
        let yt = nice_ticks(ylo, yhi, 5);
        let (x0, x1) = (xt[0], *xt.last().unwrap_or(&1.0));
        let (y0, y1) = (yt[0], *yt.last().unwrap_or(&1.0));
        let label_w = yt
            .iter()
            .map(|t| text_width(&tick_label(*t), 11.0))
            .fold(0.0, f64::max);
        let left = (label_w + 12.0).max(28.0);
        let right = WIDTH - 12.0;
        let sx = |v: f64| left + (v - x0) / (x1 - x0) * (right - left);
        let sy = |v: f64| bottom - (v - y0) / (y1 - y0) * (bottom - top);
        for t in &yt {
            self.line(left, sy(*t), right, sy(*t), "gr", true);
            self.text(
                left - 6.0,
                sy(*t) + 4.0,
                &tick_label(*t),
                11.0,
                "mu",
                "end",
                "400",
            );
        }
        for t in &xt {
            self.text(
                sx(*t),
                bottom + 16.0,
                &tick_label(*t),
                11.0,
                "mu",
                "middle",
                "400",
            );
        }
        self.line(left, bottom, right, bottom, "gr", false);
        self.text(
            0.0,
            top - 8.0,
            &fit(&d.y_label, 300.0, 11.0),
            11.0,
            "mu",
            "start",
            "400",
        );
        self.text(
            (left + right) / 2.0,
            self.height - 6.0,
            &fit(&d.x_label, 300.0, 11.0),
            11.0,
            "mu",
            "middle",
            "400",
        );
        for p in &d.points {
            let color = series_class(p.series);
            let title = if p.label.is_empty() {
                format!("{}, {}", format_number(p.x), format_number(p.y))
            } else {
                format!(
                    "{}: {}, {}",
                    p.label,
                    format_number(p.x),
                    format_number(p.y)
                )
            };
            let _ = writeln!(
                self.body,
                "<circle cx=\"{}\" cy=\"{}\" r=\"4\" class=\"f{color}\" fill-opacity=\"0.8\"><title>{}</title></circle>",
                n(sx(p.x)),
                n(sy(p.y)),
                esc(&title)
            );
        }
    }

    fn stats(&mut self) {
        let d = self.data;
        let per_row = d.stats.len().clamp(1, 4);
        let gap = 12.0;
        let w = (WIDTH - gap * (per_row as f64 - 1.0)) / per_row as f64;
        let h = 92.0;
        let rows = d.stats.len().div_ceil(per_row);
        self.height = self.top + rows as f64 * (h + gap);
        for (i, s) in d.stats.iter().enumerate() {
            let (col, row) = (i % per_row, i / per_row);
            let x = col as f64 * (w + gap);
            let y = self.top + row as f64 * (h + gap);
            let _ = writeln!(
                self.body,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"8\" class=\"sf\"/>",
                n(x + 0.5),
                n(y + 0.5),
                n(w - 1.0),
                n(h - 1.0),
            );
            let accent = series_class(i);
            let _ = writeln!(
                self.body,
                "<rect x=\"{}\" y=\"{}\" width=\"4\" height=\"{}\" rx=\"2\" class=\"f{accent}\"/>",
                n(x + 1.0),
                n(y + 14.0),
                n(h - 28.0)
            );
            self.text(
                x + 16.0,
                y + 28.0,
                &fit(&s.label, w - 24.0, 12.0),
                12.0,
                "mu",
                "start",
                "400",
            );
            let value = s.value.map(format_number).unwrap_or_else(|| "-".into());
            let size = if text_width(&value, 30.0) > w - 24.0 {
                20.0
            } else {
                30.0
            };
            self.text(
                x + 16.0,
                y + 70.0,
                &fit(&value, w - 24.0, size),
                size,
                "tx",
                "start",
                "600",
            );
        }
    }

    fn timeline(&mut self) {
        let d = self.data;
        let legend = self.legend(self.top + 12.0);
        let top = self.top + legend + 14.0;
        let step = 26.0;
        self.height = top + d.events.len() as f64 * step + 4.0;
        let axis = 104.0;
        self.line(axis, top - 8.0, axis, self.height - 8.0, "gr", false);
        for (i, e) in d.events.iter().enumerate() {
            let y = top + i as f64 * step;
            self.text(axis - 14.0, y + 4.0, &e.date, 12.0, "mu", "end", "400");
            let color = series_class(e.series);
            let _ = writeln!(
                self.body,
                "<circle cx=\"{}\" cy=\"{}\" r=\"5\" class=\"f{color}\"/>",
                n(axis),
                n(y)
            );
            let label = if e.label.is_empty() {
                "(untitled)"
            } else {
                &e.label
            };
            self.text(
                axis + 16.0,
                y + 4.0,
                &fit(label, WIDTH - axis - 20.0, 13.0),
                13.0,
                "tx",
                "start",
                "400",
            );
        }
    }

    fn finish(self) -> String {
        let title = self
            .data
            .title
            .clone()
            .unwrap_or_else(|| format!("{} chart", self.data.kind.name()));
        let h = self.height.ceil();
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" font-family=\"{FONT}\">\n\
             <title>{}</title>\n<desc>{}</desc>\n<style>{}</style>\n{}</svg>\n",
            esc(&title),
            esc(&describe(self.data)),
            self.scheme.style(),
            self.body,
            w = n(WIDTH),
            h = n(h),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_vault::chart::{Event, Point, Series, Stat};

    fn light() -> Scheme {
        Scheme::Fixed(Palette::light())
    }

    fn dark() -> Scheme {
        Scheme::Fixed(Palette::dark())
    }

    #[test]
    fn the_system_scheme_follows_the_system() {
        let s = svg(&data(ChartKind::Bar), &Scheme::System);
        assert!(s.contains("@media (prefers-color-scheme: dark)"));
        assert!(s.contains(".f0{fill:#4e79a7}"), "light first");
        assert!(s.contains(".f0{fill:#79a8d8}"), "then dark");
    }

    fn data(kind: ChartKind) -> ChartData {
        ChartData {
            kind,
            title: Some("Sources <by> year".into()),
            x_label: "year".into(),
            y_label: "count".into(),
            categories: vec!["2019".into(), "2020".into(), "<b>&".into()],
            series: vec![
                Series {
                    name: "paper".into(),
                    values: vec![Some(1.0), Some(3.0), None],
                },
                Series {
                    name: "book".into(),
                    values: vec![Some(2.0), Some(0.0), Some(1.0)],
                },
            ],
            points: vec![],
            stats: vec![],
            events: vec![],
            rows: 7,
            skipped: 0,
        }
    }

    fn well_formed(svg: &str) {
        // Every opening tag is closed: a cheap check that needs no parser.
        let opens = svg.matches("<g").count() - svg.matches("<g/").count();
        assert_eq!(opens, svg.matches("</g>").count(), "{svg}");
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.trim_end().ends_with("</svg>"));
        for bad in [
            "<script",
            "href",
            "url(",
            "https://",
            "onload",
            "foreignObject",
        ] {
            assert!(!svg.contains(bad), "{bad} in {svg}");
        }
    }

    #[test]
    fn every_kind_draws() {
        for kind in [
            ChartKind::Bar,
            ChartKind::Stacked,
            ChartKind::Line,
            ChartKind::Area,
            ChartKind::Pie,
            ChartKind::Donut,
        ] {
            let s = svg(&data(kind), &light());
            well_formed(&s);
            assert!(
                s.contains("<title>Sources &lt;by&gt; year</title>"),
                "{kind:?}"
            );
            assert!(s.contains("&lt;b&gt;&amp;"), "labels are escaped: {kind:?}");
            assert!(!s.contains("<b>&"), "{kind:?}");
        }
    }

    #[test]
    fn same_data_same_bytes() {
        let d = data(ChartKind::Bar);
        assert_eq!(svg(&d, &dark()), svg(&d, &dark()));
        assert_ne!(svg(&d, &dark()), svg(&d, &light()));
    }

    #[test]
    fn bars_carry_their_values() {
        let s = svg(&data(ChartKind::Bar), &light());
        assert!(s.contains("<title>2020 · paper: 3</title>"));
        assert!(s.contains("paper"), "a legend for two series");
        let desc = describe(&data(ChartKind::Bar));
        assert!(desc.starts_with("Bar chart of count by year."), "{desc}");
        assert!(desc.contains("2020: paper 3, book 0"), "{desc}");
    }

    #[test]
    fn stats_scatter_timeline_and_empty() {
        let mut d = data(ChartKind::Stat);
        d.stats = vec![
            Stat {
                label: "Notes".into(),
                value: Some(1234.0),
            },
            Stat {
                label: "None".into(),
                value: None,
            },
        ];
        let s = svg(&d, &light());
        well_formed(&s);
        assert!(s.contains(">1,234</text>"));

        let mut d = data(ChartKind::Scatter);
        d.points = vec![
            Point {
                x: 1.0,
                y: 2.0,
                label: "a".into(),
                series: 0,
            },
            Point {
                x: 3.0,
                y: 5.5,
                label: "b".into(),
                series: 1,
            },
        ];
        well_formed(&svg(&d, &light()));

        let mut d = data(ChartKind::Timeline);
        d.events = vec![Event {
            date: "2026-01-01".into(),
            label: "Start".into(),
            series: 0,
        }];
        let s = svg(&d, &light());
        well_formed(&s);
        assert!(s.contains(">Start</text>"));

        let mut d = data(ChartKind::Bar);
        d.categories.clear();
        d.series.clear();
        assert!(svg(&d, &light()).contains("No data"));
    }

    #[test]
    fn ticks_are_round() {
        assert_eq!(nice_ticks(0.0, 7.0, 5), [0.0, 2.0, 4.0, 6.0, 8.0]);
        assert_eq!(
            nice_ticks(0.0, 100.0, 5),
            [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]
        );
        assert_eq!(nice_ticks(0.0, 0.0, 5).len(), 6);
        assert_eq!(
            ticks_with(0.0, 1.0, 5, true),
            [0.0, 1.0],
            "counts tick by whole numbers"
        );
        assert_eq!(tick_label(15_000.0), "15k");
        assert_eq!(tick_label(0.25), "0.25");
    }

    #[test]
    fn a_colour_that_is_not_one_is_grey() {
        let mut p = Palette::light();
        p.series = vec!["red\" onload=\"x".into()];
        let s = svg(&data(ChartKind::Bar), &Scheme::Fixed(p));
        assert!(s.contains("#888888"));
        assert!(!s.contains("onload"));
    }
}
