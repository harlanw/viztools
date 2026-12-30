mod options;
pub use options::HELP;

use crate::{
    args::Arguments,
    files::Scratch,
    scan::{ReportOutput, ScanPlan},
};
use lens_core::{analysis::Workspace, model::Report, object, Error, Result, Value};
use lens_svg::Renderer;
use options::{Destination, Options};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
};

enum Input {
    Project {
        plan: ScanPlan,
        output: ReportOutput,
    },
    Saved {
        report: Report,
        path: Option<PathBuf>,
    },
}

impl Input {
    fn open(args: &Arguments) -> Result<Self> {
        let input = Path::new(args.path.as_deref().unwrap_or("."));
        if input != Path::new("-") && input.is_dir() {
            let plan = ScanPlan::new(args)?;
            let output = match args.get("report") {
                Some("-") => {
                    return Err(Error::request(
                        "--report requires a file path. Use lens scan -o - to stream a report",
                    ))
                }
                Some(dest) => ReportOutput::new(dest)?,
                None => ReportOutput::new(plan.output_dir().join("report.lens"))?,
            };
            return Ok(Self::Project { plan, output });
        }

        args.check_saved_input()?;
        let (report, path) = if input == Path::new("-") {
            let raw = io::read_to_string(io::stdin().lock())?;
            (Report::decode(&Value::parse(&raw)?)?, None)
        } else {
            (Report::load(input)?, Some(std::path::absolute(input)?))
        };
        Ok(Self::Saved { report, path })
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Project { output, .. } => Some(output.path()),
            Self::Saved { path, .. } => path.as_deref(),
        }
    }

    fn default_directory(&self) -> Result<PathBuf> {
        match self {
            Self::Project { plan, .. } => Ok(plan.output_dir().join("svg")),
            Self::Saved {
                path: Some(path), ..
            } => {
                let mut name = path.file_stem().unwrap_or_default().to_os_string();
                name.push("-svg");
                Ok(path.with_file_name(name))
            }
            Self::Saved { path: None, .. } => Ok(std::path::absolute("report-svg")?),
        }
    }
}

pub fn export(args: &Arguments) -> Result<Value> {
    let input = Input::open(args)?;
    let opts = Options::parse(args, &input)?;
    let selection = args.selection()?;
    let batch = Batch::plan(args, &opts, &input)?;
    let report_path = input.path().map(|p| p.to_string_lossy().into_owned());
    let (workspace, pending) = match input {
        Input::Project { plan, output } => {
            let scan = plan.execute()?;
            (scan.workspace, Some((output, scan.raw)))
        }
        Input::Saved { report, .. } => (Workspace::new(report)?, None),
    };
    let renderer = Renderer::new(&workspace, &selection, &opts.svg)?;
    let save_report = || match &pending {
        Some((output, raw)) => output.save(raw),
        None => Ok(()),
    };
    let Some(batch) = batch else {
        let svg = renderer.render(opts.metrics[0])?.svg;
        save_report()?;
        return Ok(Value::Text(svg));
    };

    let scratch = batch.stage()?;
    let mut results = Vec::with_capacity(opts.metrics.len());
    for (&metric, target) in opts.metrics.iter().zip(&batch.targets) {
        let doc = renderer.render(metric)?;
        let path = &target.path;
        fs::write(target.staged(&scratch), doc.svg).map_err(|e| io_error(path, e))?;
        results.push(
            object!("metric"=>metric.key, "label"=>metric.label, "unit"=>doc.unit,
            "output"=>path.to_string_lossy().as_ref(), "maximum"=>doc.maximum,
            "partial"=>doc.partial, "unavailable"=>doc.unavailable),
        );
    }
    save_report()?;
    batch.publish(&scratch)?;
    Ok(
        object!("output"=>opts.destination.path().to_string_lossy().as_ref(),
        "report"=>report_path, "report_format"=>Report::FORMAT, "scanned"=>pending.is_some(),
        "binary"=>workspace.report().binary.as_deref(),
        "total"=>results.len(), "offset"=>0_usize, "next_offset"=>Value::Null,
        "results"=>results, "definitions"=>renderer.selected(),
        "tiles"=>renderer.tile_count(),"width"=>u64::from(renderer.width()),"height"=>u64::from(renderer.height()),
        "layout"=>renderer.layout().label(),"requested_layout"=>opts.svg.layout.label(),
        "theme"=>args.get("theme").unwrap_or("dark"),"labels"=>args.get("labels").unwrap_or("auto"),
        "normalize"=>opts.svg.scope.label(),"scale"=>opts.svg.scale.label(),"per_100"=>opts.svg.per_100,
        "locality"=>args.locality.label()),
    )
}

pub fn display(out: &mut impl Write, data: &Value) -> Result<()> {
    if data["scanned"] == Value::Bool(true) {
        writeln!(out, "Saved report to {}", data.text("report")?)?;
    }
    let results = data.rows("results")?;
    if let [result] = results {
        writeln!(
            out,
            "Wrote {} to {}",
            result.text("label")?,
            result.text("output")?
        )?;
    } else {
        writeln!(
            out,
            "Wrote {} SVGs to {}",
            results.len(),
            data.text("output")?
        )?;
    }
    writeln!(
        out,
        "{} {} · {}×{} · {} layout · {} colors · {} scale",
        data["tiles"],
        if data.uint("tiles")? == 1 {
            "function"
        } else {
            "functions"
        },
        data["width"],
        data["height"],
        data.text("layout")?,
        data.text("normalize")?,
        data.text("scale")?
    )?;
    for row in results {
        if row["unavailable"] == data["tiles"] {
            if row.text("metric")? == "machine-code-size" && data["binary"] == Value::Null {
                writeln!(out, "Machine Code Size is unavailable. Scan with --binary debug/<name> to measure a binary.")?;
            } else {
                writeln!(out, "No available values for {}", row.text("metric")?)?;
            }
        }
    }
    Ok(())
}

fn io_error(path: &Path, err: io::Error) -> Error {
    Error::new("io_error", format!("{}: {err}", path.display()))
}

struct Target {
    path: PathBuf,
    replace: bool,
}

impl Target {
    fn staged(&self, scratch: &Scratch) -> PathBuf {
        scratch.0.join(self.path.file_name().unwrap())
    }
}

struct Batch {
    directory: PathBuf,
    targets: Vec<Target>,
}

impl Batch {
    fn plan(args: &Arguments, opts: &Options, input: &Input) -> Result<Option<Self>> {
        let dir = match &opts.destination {
            Destination::File(path) => path.parent().unwrap(),
            Destination::Directory(path) => path,
            Destination::Stdout => return Ok(None),
        };
        let refresh = matches!(input, Input::Project { .. }) && !args.has("output");
        let report = input.path();
        let existing = report
            .filter(|p| p.exists())
            .map(Path::canonicalize)
            .transpose()?;
        let mut targets = Vec::new();
        for metric in &opts.metrics {
            let path = match &opts.destination {
                Destination::File(p) => p.clone(),
                _ => dir.join(format!("{}.svg", metric.key)),
            };
            if report.is_some_and(|p| path.starts_with(p) || p.starts_with(&path)) {
                return Err(Error::new(
                    "invalid_output",
                    "Choose distinct paths for the report and SVGs",
                ));
            }
            let mut replace = args.has("force");
            match fs::symlink_metadata(&path) {
                Ok(info) => {
                    if !info.is_file() || Some(path.canonicalize()?) == existing {
                        return Err(Error::new(
                            "invalid_output",
                            format!("Refusing to replace {}", path.display()),
                        ));
                    }
                    if refresh && !replace {
                        let mut file = io::BufReader::new(fs::File::open(&path)?);
                        replace = lens_svg::has_lens_header(file.fill_buf()?);
                    }
                    if !replace {
                        return Err(Error::new("output_exists",format!(
                            "{} already exists. Use --force to replace matching SVGs or choose another -o path",path.display())));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_error(&path, e)),
            }
            targets.push(Target { path, replace });
        }
        Ok(Some(Self {
            directory: dir.to_owned(),
            targets,
        }))
    }

    fn stage(&self) -> Result<Scratch> {
        fs::create_dir_all(&self.directory).map_err(|e| io_error(&self.directory, e))?;
        Scratch::in_dir(&self.directory)
    }

    fn publish(self, scratch: &Scratch) -> Result<()> {
        for target in &self.targets {
            let temp = target.staged(scratch);
            if target.replace {
                fs::rename(temp, &target.path)
            } else {
                fs::hard_link(temp, &target.path)
            }
            .map_err(|e| io_error(&target.path, e))?;
        }
        Ok(())
    }
}
