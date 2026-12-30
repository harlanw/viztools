mod args;
mod files;
mod output;
mod render;
mod scan;
mod svg;

use args::Arguments;
use lens_core::{
    analysis::Workspace,
    metrics::{Metric, METRICS},
    model::Report,
    object,
    query::{QueryEngine, Rows, Scope},
    Error, Result, Value,
};
use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

const SCHEMA: &str = "rustc-lens.cli/1";

fn execute(args: &Arguments) -> Result<Value> {
    let cmd = args.command.as_str();
    let mut response = object!("schema"=>SCHEMA,"command"=>cmd);
    let mut output = output::Projection::new(args);
    if cmd == "metrics" {
        response.extend(output.page(Rows {
            metadata: Value::object(),
            results: METRICS.iter().map(Metric::describe).collect(),
        })?);
        return Ok(response);
    }
    if matches!(cmd, "scan" | "svg") {
        let result = if cmd == "scan" {
            scan::run(args)?
        } else {
            svg::export(args)?
        };
        if args.get("output") == Some("-") {
            return Ok(result);
        }
        response.extend(result);
        return Ok(response);
    }
    let path = args.path.as_deref().expect("report path parsed");
    let report = Report::load(path)?;
    response.set("report_format", Report::FORMAT);
    let workspace = Workspace::new(report)?;
    let engine = QueryEngine::new(&workspace).with_locality(args.locality);
    let selection = args.selection()?;
    let result = match cmd {
        "scopes" => {
            let by = args.get("by").unwrap_or("crate").parse::<Scope>()?;
            if by == Scope::Workspace {
                return Err(Error::request("Use --by crate, module or file"));
            }
            output.page(engine.scopes(&selection, by))?
        }
        "render" => render::render(args, &workspace, &engine.select(&selection))?,
        "summary" => output.single(engine.summary(&selection)?)?,
        "rank" | "aggregate" => output.page(engine.rank(&selection, &args.query()?)?)?,
        _ => {
            let body = engine.resolve(&selection, args.get("id"), args.get("symbol"))?;
            match cmd {
                "inspect" => output.single(engine.inspect(body)?)?,
                "explain" => output.page(engine.explain(
                    body,
                    Metric::get(args.required("metric")?)?,
                    args.depth()?,
                )?)?,
                "callers" | "callees" => output.page(engine.calls(body, cmd == "callers"))?,
                "shared-fields" => output.page(engine.shared(
                    body,
                    args.get("field"),
                    args.has("exclude-macro-only"),
                )?)?,
                _ => return Err(Error::request("Unknown command")),
            }
        }
    };
    response.extend(result);
    Ok(response)
}

fn run(argv: &[String], json: bool) -> Result<()> {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let flags = argv.iter().take_while(|s| s.as_str() != "--");
    if flags.clone().any(|a| a == "--help" || a == "-h") {
        let command = flags
            .clone()
            .find(|s| !s.starts_with('-'))
            .map(String::as_str);
        writeln!(stdout, "{}", Arguments::help(command))?;
    } else if flags.clone().any(|a| a == "--version") {
        writeln!(stdout, "lens {} ({SCHEMA})", env!("CARGO_PKG_VERSION"))?;
    } else {
        let args = Arguments::parse(argv)?;
        let result = execute(&args)?;
        if let Value::Text(raw) = &result {
            stdout.write_all(raw.as_bytes())?;
        } else if json || (args.command == "scan" && args.get("output") == Some("-")) {
            writeln!(stdout, "{result}")?;
        } else if args.command == "svg" {
            svg::display(&mut stdout, &result)?;
        } else {
            output::display(&mut stdout, &result, &args)?;
        }
    }
    stdout.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    let argv: Vec<_> = env::args().skip(1).collect();
    let json = argv
        .iter()
        .take_while(|s| s.as_str() != "--")
        .any(|a| a == "--json");
    match run(&argv, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if json {
                let mut details = error.details;
                details.set("code", error.code);
                details.set("message", error.message);
                eprintln!("{}", object!("schema"=>SCHEMA,"error"=>details));
            } else {
                eprintln!("lens: {error}");
            }
            ExitCode::from(match error.code {
                "scan_failed" | "invalid_report" | "io_error" => 3,
                _ => 2,
            })
        }
    }
}
