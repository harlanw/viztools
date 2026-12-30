use crate::{args::Arguments, files};
use lens_core::{
    analysis::Workspace, layout::MapSnapshot, model::Definition, object, Error, Result, Value,
};
use std::{collections::BTreeMap, fs, path::Path};

const CSS: &str = include_str!("../../../viewer/style.css");
const SCRIPT: &str = include_str!("../../../viewer/viewer.js");

fn sources(definitions: &[&Definition], root: &Path) -> Result<BTreeMap<String, Value>> {
    let root = fs::canonicalize(root)?;
    if !root.is_dir() {
        return Err(Error::request("--source-root must be a directory"));
    }
    let mut files = BTreeMap::new();
    for b in definitions {
        let sites = std::iter::once(&b.site)
            .chain(b.calls.iter().map(|c| &c.site))
            .chain(b.clones.iter().map(|c| &c.site))
            .chain(b.events.iter().map(|e| &e.site))
            .chain(b.fields.iter().flat_map(|f| &f.sites));
        for site in sites {
            if !site.file.ends_with(".rs") || files.contains_key(&site.file) {
                continue;
            }
            let Ok(path) = root.join(&site.file).canonicalize() else {
                continue;
            };
            if path.starts_with(&root) && path.is_file() {
                files.insert(site.file.clone(), Value::Text(fs::read_to_string(path)?));
            }
        }
    }
    Ok(files)
}

pub fn render(
    args: &Arguments,
    workspace: &Workspace,
    definitions: &[&Definition],
) -> Result<Value> {
    let output = std::path::absolute(args.required("output")?)?;
    if !output
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html"))
    {
        return Err(Error::request("Render output must be an .html file"));
    }
    let base = args.get("source-base");
    if base.is_some_and(|s| !(s.starts_with("https://") || s.starts_with("http://"))) {
        return Err(Error::request("--source-base must be an HTTP(S) URL"));
    }
    if definitions.is_empty() {
        return Err(Error::new(
            "empty_selection",
            "No functions matched. Use lens scopes REPORT to check the filters",
        ));
    }
    let files = match args.get("source-root") {
        Some(path) => sources(definitions, Path::new(path))?,
        None => BTreeMap::new(),
    };
    let count = files.len();
    let mut snapshot = MapSnapshot::new(workspace)
        .with_locality(args.locality)
        .record_for(definitions.iter().copied())?;
    snapshot.set("selection", args.filter_label());
    snapshot.set("sourceBase", base);
    snapshot.set("sources", Value::Object(files));
    let data = snapshot.to_string().replace('<', "\\u003c");
    let page = format!(
        include_str!("../../../viewer/index.html"),
        style = CSS,
        data = data,
        script = SCRIPT,
    );
    files::publish(&output, page.as_bytes())?;
    Ok(
        object!("output"=>output.to_string_lossy().as_ref(), "embedded_files"=>count, "locality"=>args.locality.label(),
               "definitions"=>definitions.len()),
    )
}
