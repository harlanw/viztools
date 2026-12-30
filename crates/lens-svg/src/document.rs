use crate::{
    grid::{Grid, HEADING},
    Labels, Layout, Options, Theme,
};
use lens_core::{
    layout::{CrateRegion, Rect, Sample, Series, Tile, Treemap},
    metrics::{Locality, Status},
    model::Definition,
    query::{Scale, Scope},
    Error, Result,
};
use std::{collections::HashSet, fmt::Write};

pub(super) const HEADER: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg" data-generator="rustc-lens" "#;

const MARGIN: f64 = 28.;
const TOP: f64 = 98.;
const BOTTOM: f64 = 52.;
const MONO: &str = "DejaVu Sans Mono,monospace";

fn fits_badge(rect: Rect) -> bool {
    rect.height > 48. && rect.width > 64.
}

struct Palette {
    background: &'static str,
    panel: &'static str,
    text: &'static str,
    muted: &'static str,
    divider: &'static str,
    missing: &'static str,
    hatch: &'static str,
}

impl Palette {
    fn new(theme: Theme) -> Self {
        match theme {
            Theme::Dark => Self {
                background: "#0d151e",
                panel: "#1b3040",
                text: "#f1f7fb",
                muted: "#acbfce",
                divider: "#0d1b25",
                missing: "#304253",
                hatch: "#475b6f",
            },
            Theme::Light => Self {
                background: "#ffffff",
                panel: "#e7eef4",
                text: "#132f40",
                muted: "#4b6171",
                divider: "#ffffff",
                missing: "#e0e7ec",
                hatch: "#c8d4dc",
            },
        }
    }

    fn color(score: Option<f64>) -> String {
        let Some(t) = score else {
            return "url(#missing)".into();
        };
        let stops = [[105., 210., 223.], [255., 241., 171.], [255., 134., 70.]];
        let i = usize::from(t >= 0.5);
        let channel = |c: usize| {
            let a = stops[i][c];
            (a + (2. * t - i as f64) * (stops[i + 1][c] - a)).round() as u8
        };
        format!("#{:02x}{:02x}{:02x}", channel(0), channel(1), channel(2))
    }
}

pub struct Canvas<'a> {
    pub(super) opts: &'a Options,
    pub(super) pixel_height: u32,
    grid: Option<Grid<'a>>,
    palette: Palette,
    width: f64,
    height: f64,
}

impl<'a> Canvas<'a> {
    pub fn new(opts: &'a Options) -> Self {
        let width = f64::from(opts.width);
        let height = f64::from(opts.height);
        let scale = (width / 1080.).min(height / 620.).min(1.);
        Self {
            opts,
            pixel_height: opts.height,
            grid: None,
            palette: Palette::new(opts.theme),
            width: width / scale,
            height: height / scale,
        }
    }
    pub fn map_width(&self) -> f64 {
        self.width - 2. * MARGIN
    }
    pub fn map_height(&self) -> f64 {
        self.height - TOP - BOTTOM
    }

    pub fn layout(&self) -> Layout {
        if self.grid.is_some() {
            Layout::Crates
        } else {
            Layout::Workspace
        }
    }

    pub fn arrange(&mut self, crates: &mut [CrateRegion<'a>]) -> Result<()> {
        match self.opts.layout {
            Layout::Workspace => return Ok(()),
            Layout::Auto if crates.iter().all(|c| fits_badge(c.rect)) => return Ok(()),
            _ => {}
        }

        let width = f64::from(self.opts.width);
        let scale = (width / 1080.).min(1.);
        self.width = width / scale;
        let margins = (TOP + BOTTOM) * scale;
        let minimum = f64::from(self.opts.height) - margins;
        let grid = Grid::fit(
            crates,
            self.map_width() * scale,
            minimum,
            self.opts.labels != Labels::None,
        );
        if grid.height > minimum {
            let height = (grid.height + margins).ceil();
            if height > f64::from(u32::MAX) {
                return Err(Error::request(
                    "SVG grid is too tall. Filter the selection or increase --size width",
                ));
            }
            self.pixel_height = height as u32;
        }
        self.height = f64::from(self.pixel_height) / scale;
        self.grid = Some(grid);
        Ok(())
    }

    pub fn render(&self, map: &Treemap, series: &Series) -> String {
        let mut out = String::with_capacity(4096 + map.tiles.len() * 480);
        let p = &self.palette;
        let title = escape(&self.opts.title);
        let label = escape(series.metric.label);
        let unit = escape(&series.unit());
        let locality = series
            .locality
            .map(|mode| format!(r#" data-locality="{}""#, mode.label()))
            .unwrap_or_default();
        let layout = self.layout().label();
        let area = if self.grid.is_some() {
            "Tile area follows expression count within each crate. Crate shares use the selected expression total."
        } else {
            "Tile size follows expression count."
        };
        writeln!(out,r##"{HEADER}xmlns:xlink="http://www.w3.org/1999/xlink" role="img" aria-labelledby="title description" width="{}" height="{}" viewBox="0 0 {:.4} {:.4}" font-family="DejaVu Sans,sans-serif" data-layout="{layout}" data-metric="{}"{locality}>
<title id="title">{title} · {label} · Rustc Lens</title>
<desc id="description">{}. {}. {area} Color shows {label} in {unit}. Hatched tiles have no measurement. An asterisk marks a partial value.</desc>
<defs>
<linearGradient id="scale"><stop stop-color="#69d2df"/><stop offset=".5" stop-color="#fff1ab"/><stop offset="1" stop-color="#ff8646"/></linearGradient>
<pattern id="missing" patternUnits="userSpaceOnUse" width="8" height="8"><rect width="8" height="8" fill="{}"/><path d="M-1 1L1 -1 M0 8L8 0 M7 9L9 7" stroke="{}" stroke-width="1.3"/></pattern>
</defs>
<rect width="100%" height="100%" fill="{}"/>"##,
            self.opts.width,self.pixel_height,self.width,self.height,series.metric.key,count(map.tiles.len(),"function"),escape(series.metric.description),p.missing,p.hatch,p.background).unwrap();
        self.header(&mut out, series, &label, &unit);
        let scale = if self.grid.is_some() && self.width != f64::from(self.opts.width) {
            format!(" scale({})", self.width / f64::from(self.opts.width))
        } else {
            String::new()
        };
        writeln!(
            out,
            r#"<g id="treemap" transform="translate({MARGIN} {TOP}){scale}" font-family="{MONO}">"#
        )
        .unwrap();
        if let Some(grid) = &self.grid {
            self.crate_headings(&mut out, grid);
        }
        let badges = self.badges(map);
        for (tile, sample) in map.tiles.iter().zip(&series.samples) {
            self.tile(&mut out, tile, sample, &badges, &unit);
        }
        writeln!(
            out,
            r#"<g pointer-events="none" fill="none" stroke="{}">"#,
            p.divider
        )
        .unwrap();
        for r in &map.regions {
            let Rect {
                x,
                y,
                width,
                height,
            } = r.rect;
            let stroke = [4_f64, 2., 1.2][r.level].min(width / 4.).min(height / 4.);
            writeln!(out,r#"<rect x="{x:.4}" y="{y:.4}" width="{width:.4}" height="{height:.4}" stroke-width="{stroke:.3}"/>"#).unwrap();
        }
        out.push_str("</g>\n");
        for badge in badges {
            let Rect {
                x,
                y,
                width,
                height,
            } = badge.rect;
            writeln!(out,r##"<g pointer-events="none" transform="translate({x:.4} {y:.4})"><rect width="{width:.2}" height="{height}" rx="3" fill="#102634"/><text x="9" y="16" fill="#f2f8fc" font-size="12" font-weight="bold">{}</text></g>"##,escape(&badge.name)).unwrap();
        }
        out.push_str("</g>\n");
        self.footer(&mut out, map, series);
        out.push_str("</svg>\n");
        out
    }

    fn header(&self, out: &mut String, series: &Series, label: &str, unit: &str) {
        let p = &self.palette;
        let title = fit(&self.opts.title, self.width - 640., 13.);
        writeln!(out,r##"<g transform="translate({MARGIN} 20)">
<rect width="9" height="18" rx="1.5" fill="#69d2df"/><rect x="11" width="7" height="7" rx="1.5" fill="#ff8646"/><rect x="11" y="9" width="7" height="9" rx="1.5" fill="#fff1ab"/>
<text x="27" y="14" font-size="13" font-weight="bold" letter-spacing="1.6" fill="{}">RUSTC LENS</text>
<text x="148" y="14" font-family="{MONO}" font-size="13" fill="{}">/  {}</text>
<text y="57" font-size="32" font-weight="bold" fill="{}">{label}</text>
</g>"##,p.text,p.muted,escape(&title),p.text).unwrap();
        let scale = match self.opts.scale {
            Scale::Linear => "Linear",
            Scale::Sqrt => "Square root",
            Scale::Log => "Logarithmic",
            Scale::Percentile => "Percentile",
        };
        let scope = match self.opts.scope {
            Scope::Workspace => "Workspace",
            Scope::Module => "Per module",
            Scope::Crate => "Per crate",
            Scope::File => "Per file",
        };
        let calls = match series.locality {
            Some(Locality::Workspace) => "  ·  Workspace calls",
            Some(Locality::Classified) => "  ·  Classified calls",
            None => "",
        };
        writeln!(out,r#"<g id="legend" transform="translate({:.2} 20)" fill="{}" font-size="14" text-anchor="end">
<text y="15">{scope}  ·  {scale}  ·  {unit}{calls}</text>"#,self.width-MARGIN,p.muted).unwrap();
        match series.maximum {
            Some(max) if max > 0. => {
                let high = if self.opts.scope == Scope::Workspace {
                    number(max)
                } else {
                    "Local max".to_owned()
                };
                let end = high.chars().count() as f64 * 10. + 14.;
                writeln!(out,r#"<g font-size="15" font-family="{MONO}" fill="{}"><text x="-410" y="52">0</text><rect x="-396" y="40" width="{}" height="12" rx="3" fill="url(#scale)"/><text y="52">{high}</text></g>"#,p.text,396.-end).unwrap();
            }
            _ => {
                let (fill, description) = if series.maximum.is_some() {
                    ("#69d2df", "All measured values are zero")
                } else {
                    ("url(#missing)", "No available measurements")
                };
                writeln!(out,r#"<rect x="-16" y="38" width="16" height="16" rx="2" fill="{fill}"/><text x="-26" y="51" fill="{}">{description}</text>"#,p.text).unwrap();
            }
        }
        out.push_str("</g>\n");
    }

    fn footer(&self, out: &mut String, map: &Treemap, series: &Series) {
        let files = map
            .tiles
            .iter()
            .map(|t| &t.body.site.file)
            .collect::<HashSet<_>>()
            .len();
        let crates = map.regions.iter().filter(|r| r.level == 0).count();
        let mut notes = Vec::new();
        if series.metric.estimate {
            notes.push("Static estimate".to_owned());
        }
        if series.partial > 0 {
            notes.push(format!("* {} partial", series.partial));
        }
        let mut right = self.width - MARGIN;
        if series.unavailable > 0 {
            notes.push(format!("{} unavailable", series.unavailable));
            writeln!(
                out,
                r#"<rect x="{:.2}" y="{:.2}" width="15" height="15" rx="2" fill="url(#missing)"/>"#,
                right - 15.,
                self.height - 34.
            )
            .unwrap();
            right -= 22.;
        }
        writeln!(out,r#"<g transform="translate(0 {:.2})" font-size="14" fill="{}"><text x="{MARGIN}">{}  ·  {}  ·  {}</text><text x="{:.2}" text-anchor="end">{}</text></g>"#,
            self.height-21., self.palette.muted, count(map.tiles.len(),"function"),
            count(crates,"crate"), count(files,"file"), right,notes.join("  ·  ")).unwrap();
    }

    fn crate_headings(&self, out: &mut String, grid: &Grid) {
        if self.opts.labels == Labels::None {
            return;
        }
        let p = &self.palette;
        for panel in &grid.panels {
            let Rect { x, y, width, .. } = panel.rect;
            let percent = if panel.share < 0.0001 {
                "<0.01%".to_owned()
            } else {
                format!("{}%", number(100. * panel.share))
            };
            let share = if self.opts.labels == Labels::Auto {
                format!("{percent} expr.")
            } else {
                String::new()
            };
            let name = fit(panel.name, width - 34. - columns(&share) as f64 * 8., 14.);
            writeln!(
                out,
                r#"<g class="crate-heading" data-crate-id="{}" transform="translate({x:.4} {:.4})">
<title>{} · {} of selected expressions · {}</title>
<rect width="{width:.4}" height="{HEADING}" fill="{}"/>
<text x="11" y="22" font-size="14" font-weight="bold" fill="{}">{}</text>"#,
                escape(panel.id),
                y - HEADING,
                escape(panel.name),
                escape(&percent),
                escape(panel.id),
                p.panel,
                p.text,
                escape(&name)
            )
            .unwrap();
            if !share.is_empty() {
                writeln!(out, r#"<text x="{:.4}" y="22" font-size="12" text-anchor="end" fill="{}">{}</text>"#,
                    width - 11., p.muted, escape(&share)).unwrap();
            }
            out.push_str("</g>\n");
        }
    }

    fn badges(&self, map: &Treemap) -> Vec<Badge> {
        if self.opts.labels == Labels::None || self.grid.is_some() {
            return vec![];
        }
        map.regions
            .iter()
            .filter(|r| r.level == 0 && fits_badge(r.rect))
            .map(|r| {
                let name = fit(r.crate_name, r.rect.width - 20., 12.);
                let rect = Rect {
                    width: (columns(&name) as f64 * 7.55 + 19.).min(r.rect.width),
                    height: 24.,
                    ..r.rect
                };
                Badge { name, rect }
            })
            .collect()
    }

    fn tile(&self, out: &mut String, tile: &Tile, sample: &Sample, badges: &[Badge], unit: &str) {
        let b = tile.body;
        let Rect {
            x,
            y,
            width,
            height,
        } = tile.rect;
        let fill = Palette::color(sample.score);
        let status = sample.measurement.status;
        let value = sample.value.map(number).unwrap_or_else(|| "—".into());
        let mut note = match &sample.measurement.reason {
            Some(reason) => format!("Unavailable ({})", escape(reason)),
            None => format!("{value} {unit} · {}", status.label()),
        };
        let m = &sample.measurement;
        if let (Some(_), Some((local, counted))) = (m.locality, m.ratio) {
            write!(
                note,
                " · {local}/{counted} local · {} excluded",
                m.total - m.known
            )
            .unwrap();
        }
        let raw = sample.value.map(|x| x.to_string()).unwrap_or_default();
        let link = self
            .opts
            .source_base
            .as_deref()
            .and_then(|base| source_link(base, b));
        if let Some(url) = &link {
            write!(out, r#"<a xlink:href="{}">"#, escape(url)).unwrap();
        }
        let stroke = 1.3_f64.min(width * 0.18).min(height * 0.18);
        writeln!(out,r#"<g class="tile" data-id="{}" data-status="{}" data-value="{raw}">
<title>{} · {}
{note}
{}:{} · {} expressions</title>
<rect x="{x:.4}" y="{y:.4}" width="{width:.4}" height="{height:.4}" fill="{fill}" stroke="{}" stroke-width="{stroke:.3}"/>"#,
             escape(&b.id),status.label(),escape(&b.crate_name),escape(&b.name),escape(&b.site.file),b.site.line,b.expressions,self.palette.divider).unwrap();

        if self.opts.labels != Labels::None && width > 48. && height > 19. {
            let mut top = y;
            for Badge { rect: r, .. } in badges {
                if x < r.x + r.width && x + width > r.x + 0.01 && y + height > r.y + 0.01 {
                    top = top.max(r.y + r.height);
                }
            }
            let h = y + height - top;
            if h > 19. {
                let cx = x + width / 2.;
                let cy = top + h / 2.;
                let font = if width >= 150. && h > 72. {
                    15.
                } else if width >= 90. && h > 42. {
                    13.
                } else {
                    11.
                };
                let symbol = b.name.rsplit("::").next().unwrap_or(&b.name);
                let name = fit(symbol, width - 11., font);
                let text = if sample.value.is_some() {
                    "#0c2933"
                } else {
                    self.palette.text
                };
                let mut line = value;
                if status == Status::Partial {
                    line.push('*');
                }
                let show_value = self.opts.labels == Labels::Auto
                    && h > font * 2. + 12.
                    && (columns(&line) as f64) * font * 0.64 < width - 10.;
                let baseline = cy
                    + if show_value {
                        -font * 0.36
                    } else {
                        font * 0.34
                    };
                write!(out,r#"<g fill="{text}" text-anchor="middle" pointer-events="none"><text x="{cx:.3}" y="{baseline:.3}" font-weight="bold" font-size="{font}">{}</text>"#,escape(&name)).unwrap();
                if show_value {
                    write!(
                        out,
                        r#"<text x="{cx:.3}" y="{:.3}" font-size="{}">{line}</text>"#,
                        cy + font,
                        font - 1.
                    )
                    .unwrap();
                }
                out.push_str("</g>\n");
            }
        }
        out.push_str("</g>");
        if link.is_some() {
            out.push_str("</a>");
        }
        out.push('\n');
    }
}

struct Badge {
    name: String,
    rect: Rect,
}

fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn number(value: f64) -> String {
    if value > 0. && !(0.01..1e12).contains(&value) {
        return format!("{value:.2e}");
    }
    let mut s = format!("{value:.2}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    let mut pos = s.find('.').unwrap_or(s.len());
    while pos > 3 {
        pos -= 3;
        s.insert(pos, ',');
    }
    s
}

fn columns(s: &str) -> usize {
    s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}
fn fit(text: &str, width: f64, font: f64) -> String {
    let limit = (width / (font * 0.65)) as usize;
    if columns(text) <= limit {
        return text.into();
    }
    let mut used = 2;
    let mut out: String = text
        .chars()
        .take_while(|c| {
            used += if c.is_ascii() { 1 } else { 2 };
            used <= limit
        })
        .collect();
    out.push('…');
    out
}

fn escape(s: &str) -> String {
    let mut escaped = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\u{fffe}' | '\u{ffff}' => escaped.push('�'),
            c if c.is_control() => escaped.push(' '),
            _ => escaped.push(c),
        }
    }
    escaped
}

fn source_link(base: &str, b: &Definition) -> Option<String> {
    let path = &b.site.file;
    if path.starts_with('/')
        || path.contains('\\')
        || path.split('/').any(|p| p == ".." || p == ".")
    {
        return None;
    }
    let mut url = format!("{}/", base.trim_end_matches('/'));
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~') {
            url.push(byte as char);
        } else {
            write!(url, "%{byte:02X}").unwrap();
        }
    }
    write!(url, "#L{}", b.site.line).unwrap();
    Some(url)
}
