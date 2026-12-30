mod document;
mod grid;

use document::Canvas;
use lens_core::{
    analysis::Workspace,
    layout::Treemap,
    metrics::{Locality, Metric},
    query::{Scale, Scope, Selection},
    Error, Result,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Labels {
    Auto,
    Names,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Auto,
    Workspace,
    Crates,
}

impl Layout {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Workspace => "workspace",
            Self::Crates => "crates",
        }
    }
}

#[derive(Clone)]
pub struct Options {
    pub width: u32,
    pub height: u32,
    pub layout: Layout,
    pub theme: Theme,
    pub labels: Labels,
    pub title: String,
    pub source_base: Option<String>,
    pub scope: Scope,
    pub scale: Scale,
    pub per_100: bool,
    pub locality: Locality,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 1600,
            height: 1000,
            layout: Layout::Auto,
            theme: Theme::Dark,
            labels: Labels::Auto,
            title: "Workspace".into(),
            source_base: None,
            scope: Scope::Workspace,
            scale: Scale::Sqrt,
            per_100: false,
            locality: Locality::Workspace,
        }
    }
}

impl Options {
    pub fn validate(&self) -> Result<()> {
        if self.width < 320 || self.height < 200 {
            return Err(Error::request("SVG dimensions must be at least 320x200"));
        }
        if let Some(url) = &self.source_base {
            if !url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                .is_some_and(|rest| {
                    !rest.is_empty()
                        && !rest.starts_with('/')
                        && !rest.contains(['?', '#'])
                        && !rest.contains(char::is_whitespace)
                })
            {
                return Err(Error::request(
                    "Use an HTTP(S) source URL prefix without a query or fragment",
                ));
            }
        }
        Ok(())
    }
}

pub struct Document {
    pub svg: String,
    pub unit: String,
    pub maximum: Option<f64>,
    pub partial: usize,
    pub unavailable: usize,
}

pub struct Renderer<'a> {
    canvas: Canvas<'a>,
    map: Treemap<'a>,
}

impl<'a> Renderer<'a> {
    pub fn new(
        workspace: &'a Workspace,
        selection: &Selection,
        options: &'a Options,
    ) -> Result<Self> {
        options.validate()?;
        let mut canvas = Canvas::new(options);
        let map = Treemap::fit_with_crates(
            workspace,
            selection,
            canvas.map_width(),
            canvas.map_height(),
            |crates| canvas.arrange(crates),
        )?
        .with_locality(options.locality);
        Ok(Self { canvas, map })
    }

    pub fn layout(&self) -> Layout {
        self.canvas.layout()
    }

    pub fn width(&self) -> u32 {
        self.canvas.opts.width
    }

    pub fn height(&self) -> u32 {
        self.canvas.pixel_height
    }

    pub fn selected(&self) -> usize {
        self.map.selected
    }

    pub fn tile_count(&self) -> usize {
        self.map.tiles.len()
    }

    pub fn render(&self, metric: &'static Metric) -> Result<Document> {
        let opts = self.canvas.opts;
        let series = self
            .map
            .series(metric, opts.scope, opts.scale, opts.per_100)?;
        Ok(Document {
            svg: self.canvas.render(&self.map, &series),
            unit: series.unit(),
            maximum: series.maximum,
            partial: series.partial,
            unavailable: series.unavailable,
        })
    }
}

pub fn has_lens_header(prefix: &[u8]) -> bool {
    prefix.starts_with(document::HEADER.as_bytes())
}
