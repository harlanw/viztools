use super::Input;
use crate::args::Arguments;
use lens_core::{
    metrics::{Metric, METRICS},
    query::{Scale, Scope},
    Error, Result,
};
use lens_svg::{Labels, Layout, Options as SvgOptions, Theme};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub const HELP: &str = r#"Scan a Cargo workspace and export standalone SVG treemaps.

Usage: lens svg [WORKSPACE] [-m KEY]... [-o PATH] [OPTIONS] [-- CARGO_ARGS...]
       lens svg REPORT      [-m KEY]... [-o PATH] [OPTIONS]

With a directory (default .), build once, save target/lens/report.lens and
refresh the selected maps in target/lens/svg/ under that directory.
Only build projects you trust. Cargo can run build scripts and macros.

With a saved report, skip Cargo and write to <report-stem>-svg/ beside it.
Use - to read a report from stdin and default to ./report-svg/.

Metrics
  -m, --metric KEY        Repeat -m or separate metric keys with commas.
      --all               Export every metric (default).
  List keys with 'lens metrics --select metric,label'.

Output
  -o, --output PATH       Directory for maps, or a .svg file for one metric.
                          Use - for one SVG on stdout. Diagnostics go to stderr.
  -f, --force             Replace matching SVGs at a chosen destination.

Build a workspace
      --report PATH       Write or refresh the full report at this path.
                          Map filters leave the saved report complete.
      --package NAME      Build one package (default entire workspace).
      --bin NAME          Build a specific binary target.
      --binary PATH       Measure machine code in a binary under Cargo's
                          target directory, for example debug/app.
      --release           Use Cargo's release profile.
      --features LIST     Enable Cargo features.
      --all-features      Enable all features.
      --no-default-features  Disable default features.
      --locked            Require an up-to-date Cargo.lock.
      --offline           Disable Cargo network access.
      -- CARGO_ARGS...    Pass flags to Cargo. Include --workspace if needed.

Appearance
      --layout MODE       auto (default), workspace, or crates. Auto uses a
                          crate grid if a workspace crate label would disappear.
      --size WIDTHxHEIGHT Canvas in pixels (default 1600x1000, minimum 320x200).
                          In the crate grid, height is a minimum and grows by row.
      --theme THEME       dark (default) or light.
      --labels MODE       auto (names and values), names, or none.
      --title TEXT        Custom heading above the metric name.
      --source-base URL   Link tiles to source lines under an HTTP(S) prefix.

Comparison
      --locality MODE     workspace (default) uses linked calls for both metrics.
                          classified also counts known other-crate calls for
                          module locality. File locality still needs a target.
      --normalize SCOPE   workspace (default), crate, module, or file.
      --scale SCALE       sqrt (default), linear, log, or percentile.
      --per-100           Show eligible counts and bytes per 100 expressions.
                          Other metrics retain their original units.
{filters}

General
      --json              Print a JSON manifest. Incompatible with -o -.
  -h, --help              Show this help.

Examples
  lens svg
  lens svg . --binary debug/lens --json
  lens svg ./my-crate -m copy-volume --report code.lens -o copies.svg
  lens svg report.lens -m copy-volume -o copies.svg
  lens svg report.lens --layout crates -m calls -o crates.svg
  lens svg report.lens -m calls,dynamic-dispatch -o docs/maps --theme light
  lens svg - -m size --labels none -o -"#;

pub enum Destination {
    Stdout,
    File(PathBuf),
    Directory(PathBuf),
}

impl Destination {
    pub fn path(&self) -> &Path {
        match self {
            Self::File(p) | Self::Directory(p) => p,
            Self::Stdout => Path::new("-"),
        }
    }

    fn parse(args: &Arguments, input: &Input, count: usize) -> Result<Self> {
        if args.get("output") == Some("-") {
            if args.has("json") || args.has("force") {
                return Err(Error::request(
                    "SVG stdout cannot be combined with --json or --force",
                ));
            }
            if count != 1 {
                return Err(Error::request(
                    "Select one metric with -m KEY for stdout, or use -o DIR",
                ));
            }
            return Ok(Self::Stdout);
        }
        let path = match args.get("output") {
            Some(path) => std::path::absolute(path)?,
            None => input.default_directory()?,
        };
        if !path.is_dir()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
        {
            if count != 1 {
                return Err(Error::request(format!(
                    "A single .svg file needs one metric, got {count}. Use -m KEY or -o DIR"
                )));
            }
            Ok(Self::File(path))
        } else if path.exists() && !path.is_dir() {
            Err(Error::request(format!(
                "Expected a directory or .svg filename at {}",
                path.display()
            )))
        } else {
            Ok(Self::Directory(path))
        }
    }
}

pub struct Options {
    pub metrics: Vec<&'static Metric>,
    pub destination: Destination,
    pub svg: SvgOptions,
}

impl Options {
    pub(super) fn parse(args: &Arguments, input: &Input) -> Result<Self> {
        let metrics = Self::metrics(args)?;
        let destination = Destination::parse(args, input, metrics.len())?;
        let mut svg = SvgOptions {
            source_base: args.get("source-base").map(str::to_owned),
            per_100: args.has("per-100"),
            locality: args.locality,
            ..Default::default()
        };
        if let Some(layout) = args.get("layout") {
            svg.layout = match layout {
                "auto" => Layout::Auto,
                "workspace" => Layout::Workspace,
                "crates" => Layout::Crates,
                _ => return Err(Error::request("Use --layout auto, workspace or crates")),
            };
        }
        if let Some(size) = args.get("size") {
            (svg.width, svg.height) = size
                .split_once(['x', 'X', '×'])
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                .ok_or_else(|| {
                    Error::request(format!(
                        "Invalid --size '{size}'. Use WIDTHxHEIGHT, at least 320x200"
                    ))
                })?;
        }
        if let Some(theme) = args.get("theme") {
            svg.theme = match theme {
                "dark" => Theme::Dark,
                "light" => Theme::Light,
                _ => return Err(Error::request("Use --theme dark or light")),
            };
        }
        if let Some(labels) = args.get("labels") {
            svg.labels = match labels {
                "auto" => Labels::Auto,
                "names" => Labels::Names,
                "none" => Labels::None,
                _ => return Err(Error::request("Use --labels auto, names or none")),
            };
        }
        if let Some(scope) = args.get("normalize") {
            svg.scope = scope
                .parse::<Scope>()
                .map_err(|_| Error::request("Use --normalize workspace, crate, module or file"))?;
        }
        if let Some(scale) = args.get("scale") {
            svg.scale = scale
                .parse::<Scale>()
                .map_err(|_| Error::request("Use --scale sqrt, linear, log or percentile"))?;
        }
        if svg.per_100 && !metrics.iter().any(|m| m.supports_rate()) {
            return Err(Error::request(
                "None of the selected metrics supports --per-100",
            ));
        }
        if let Some(title) = args.get("title") {
            svg.title = title.into();
        } else {
            let mut parts = Vec::new();
            if let Some(name) = input
                .path()
                .and_then(Path::file_stem)
                .and_then(|s| s.to_str())
                .filter(|s| *s != "report")
            {
                parts.push(name.to_string());
            }
            let filters = args.filter_label();
            if !filters.is_empty() {
                parts.push(filters);
            }
            if !parts.is_empty() {
                svg.title = parts.join("  /  ");
            }
        }
        svg.validate()?;
        Ok(Self {
            metrics,
            destination,
            svg,
        })
    }

    fn metrics(args: &Arguments) -> Result<Vec<&'static Metric>> {
        if !args.has("metric") {
            return Ok(METRICS.iter().collect());
        }
        if args.has("all") {
            return Err(Error::request("Choose either --all or --metric KEY"));
        }
        let mut seen = BTreeSet::new();
        let mut metrics = vec![];
        for key in args
            .values("metric")
            .flat_map(|keys| keys.split(','))
            .map(str::trim)
        {
            if key.is_empty() {
                return Err(Error::request("Empty metric in --metric list"));
            }
            if seen.insert(key) {
                metrics.push(Metric::get(key)?);
            }
        }
        Ok(metrics)
    }
}
