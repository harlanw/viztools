pub mod json;
mod merge;
pub use merge::ReportBuilder;

use crate::{model::*, Error, Result, Value};
use std::{collections::BTreeMap, fs, path::Path};

fn optional_text(value: &Value) -> Result<Option<String>> {
    match value {
        Value::Null => Ok(None),
        Value::Text(s) => Ok(Some(s.clone())),
        _ => Err(Error::report("Expected string or null")),
    }
}

fn optional_number(value: &Value) -> Result<Option<u64>> {
    match value {
        Value::Null => Ok(None),
        Value::UInt(n) => Ok(Some(*n)),
        _ => Err(Error::report("Expected nonnegative integer or null")),
    }
}

fn id(v: &Value, key: &str) -> Result<String> {
    let s = v.text(key)?;
    if s.is_empty() {
        return Err(Error::report(format!("Empty {key}")));
    }
    Ok(s.to_owned())
}

fn decode_rows<T>(row: &Value, key: &str, decode: fn(&Value) -> Result<T>) -> Result<Vec<T>> {
    row.rows(key)?.iter().map(decode).collect()
}

fn site(row: &Value) -> Result<Site> {
    let line = row.uint("line")?;
    let column = row.uint("column")?;
    if line == 0 || column == 0 {
        return Err(Error::report("Invalid source location"));
    }
    Ok(Site {
        file: row.text("file")?.into(),
        line,
        column,
    })
}

fn call(row: &Value) -> Result<CallSite> {
    let dispatch = match row.text("dispatch")? {
        "direct" => Dispatch::Direct,
        "virtual" => Dispatch::Virtual,
        "closure" => Dispatch::Closure,
        "pointer" => Dispatch::Pointer,
        "generic" => Dispatch::Generic,
        "shim" => Dispatch::Shim,
        "unknown" => Dispatch::Unknown,
        _ => return Err(Error::report("Invalid dispatch classification")),
    };
    Ok(CallSite {
        site: site(row)?,
        name: row.text("name")?.into(),
        target: optional_text(&row["target"])?,
        declared: optional_text(&row["declared"])?,
        dispatch,
        target_crate: optional_text(&row["target_crate"])?,
    })
}

fn field(row: &Value) -> Result<Field> {
    Ok(Field {
        id: id(row, "field_id")?,
        type_id: id(row, "type_id")?,
        name: row.text("field")?.into(),
        sites: decode_rows(row, "sites", site)?,
    })
}

fn event(row: &Value) -> Result<Event> {
    let kind = row.text("kind")?;
    let depth = optional_number(&row["depth"])?;
    if matches!(kind, "loop" | "branch") && depth.unwrap_or_default() == 0 {
        return Err(Error::report("Invalid nesting depth"));
    }
    Ok(Event {
        site: site(row)?,
        kind: kind.into(),
        detail: row.text("detail")?.into(),
        depth,
        bytes: optional_number(&row["bytes"])?,
        subject: optional_text(&row["subject"])?,
    })
}

fn clone_site(row: &Value) -> Result<CloneSite> {
    let Value::Bool(known_copy) = row["known_copy"] else {
        return Err(Error::report("Invalid clone proof"));
    };
    Ok(CloneSite {
        site: site(row)?,
        receiver: row.text("receiver")?.into(),
        known_copy,
    })
}

fn instance(row: &Value) -> Result<Instance> {
    Ok(Instance {
        symbol: row.text("symbol")?.into(),
        instance: row.text("instance")?.into(),
        linked_bytes: optional_number(&row["linked_bytes"])?,
    })
}

fn definition(row: &Value) -> Result<Definition> {
    let expressions = row.uint("expressions")?;
    let branches = row.uint("branches")?;
    let macro_expressions = row.uint("macro_expressions")?;
    let macros = row["macros"]
        .as_object()?
        .iter()
        .map(|(k, v)| {
            Ok((
                k.clone(),
                v.as_u64()
                    .ok_or_else(|| Error::report("Invalid macro count"))?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    if macro_expressions > expressions
        || macros.values().try_fold(0_u64, |a, &n| a.checked_add(n)) != Some(macro_expressions)
    {
        return Err(Error::report("Inconsistent macro counts"));
    }
    let events = decode_rows(row, "events", event)?;
    if events.iter().filter(|e| e.kind == "branch").count() as u64 != branches {
        return Err(Error::report("Branch count disagrees with events"));
    }
    Ok(Definition {
        id: id(row, "id")?,
        name: row.text("name")?.into(),
        kind: row.text("kind")?.into(),
        site: site(row)?,
        crate_name: row.text("crate")?.into(),
        crate_id: id(row, "crate_id")?,
        module_id: id(row, "module_id")?,
        module: id(row, "module")?,
        expressions,
        branches,
        macro_expressions,
        macros,
        calls: decode_rows(row, "calls", call)?,
        fields: decode_rows(row, "fields", field)?,
        events,
        clones: decode_rows(row, "clones", clone_site)?,
        instances: decode_rows(row, "instances", instance)?,
    })
}

impl Report {
    pub const FORMAT: u64 = 2;

    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let source = fs::read_to_string(path)
            .map_err(|e| Error::new("io_error", format!("Cannot read {}: {e}", path.display())))?;
        Self::decode(&Value::parse(&source)?)
    }

    pub fn decode(root: &Value) -> Result<Self> {
        let format = root.uint("format")?;
        if format != Self::FORMAT {
            return Err(Error::report(format!("Unsupported report format {format}")));
        }
        root["build"].as_object()?;
        let binary = root
            .get("binary")
            .ok_or_else(|| Error::report("Missing binary metadata"))?;
        Ok(Self {
            rustc: root.text("rustc")?.into(),
            binary: optional_text(binary)?,
            build: root["build"].clone(),
            bodies: decode_rows(root, "bodies", definition)?,
        })
    }
}
