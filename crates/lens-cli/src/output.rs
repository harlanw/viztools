use crate::args::Arguments;
use lens_core::{query::Rows, Error, Result, Value};
use std::{collections::BTreeSet, io::Write};

pub struct Projection<'a> {
    args: &'a Arguments,
    names: Vec<&'a str>,
}

impl<'a> Projection<'a> {
    pub fn new(args: &'a Arguments) -> Self {
        let names = args
            .get("select")
            .map(|s| s.split(',').map(str::trim).collect())
            .unwrap_or_default();
        Self { args, names }
    }

    fn project(&self, rows: Vec<Value>) -> Result<Vec<Value>> {
        if self.names.is_empty() || rows.is_empty() {
            return Ok(rows);
        }
        let mut missing: BTreeSet<_> = self.names.iter().copied().collect();
        let results = rows
            .into_iter()
            .map(|row| {
                let mut selected = Value::object();
                for &name in &self.names {
                    let value = name
                        .split('.')
                        .try_fold(&row, |current, key| current.get(key));
                    if value.is_some() {
                        missing.remove(name);
                    }
                    selected.set(name, value);
                }
                selected
            })
            .collect();
        if !missing.is_empty() {
            return Err(Error::request(format!(
                "Unknown fields: {}",
                missing.into_iter().collect::<Vec<_>>().join(", ")
            )));
        }
        Ok(results)
    }

    pub fn single(&self, row: Value) -> Result<Value> {
        Ok(self.project(vec![row])?.remove(0))
    }

    pub fn page(&mut self, rows: Rows) -> Result<Value> {
        let offset = self.args.number("offset", 0)?;
        let limit = self.args.number(
            "limit",
            if self.args.command == "metrics" {
                50
            } else {
                20
            },
        )?;
        if limit == 0 {
            return Err(Error::request("--limit must be positive"));
        }
        let total = rows.results.len();
        let end = offset.saturating_add(limit);
        let mut response = rows.metadata;
        let results = self.project(rows.results)?;
        response.set("total", total);
        response.set("offset", offset);
        response.set("next_offset", (end < total).then_some(end));
        response.set(
            "results",
            Value::array(results.into_iter().skip(offset).take(limit)),
        );
        Ok(response)
    }
}

fn locality_counts(measurement: &Value) -> String {
    match (
        measurement["locality"].as_str(),
        measurement["denominator"].as_u64(),
    ) {
        (Some(mode), Some(den)) => format!(
            " · {mode} · {}/{den} local · {} excluded",
            measurement["numerator"], measurement["excluded"]
        ),
        _ => String::new(),
    }
}

pub fn display(out: &mut impl Write, data: &Value, args: &Arguments) -> Result<()> {
    let Value::Array(rows) = &data["results"] else {
        for (k, v) in data.as_object()? {
            if k == "schema" || k == "command" {
                continue;
            }
            if k == "measurements" {
                for m in v.as_object()?.values() {
                    writeln!(
                        out,
                        "{:24} {} {} ({}){}",
                        m.text("label")?,
                        m["value"],
                        m.text("unit")?,
                        m.text("status")?,
                        locality_counts(m)
                    )?;
                }
            } else {
                writeln!(out, "{k:24} {}", cell(v))?;
            }
        }
        return Ok(());
    };
    if data.get("measurement").is_some() {
        let m = &data["measurement"];
        writeln!(
            out,
            "{}  {} {}  ({}){}",
            data["metric"].text("label")?,
            m["value"],
            data["metric"].text("unit")?,
            m.text("status")?,
            locality_counts(m)
        )?;
    } else if data.get("metric").is_some() {
        writeln!(
            out,
            "{} ({})  depth={}  by={}{}",
            data.text("label")?,
            data.text("unit")?,
            cell(&data["depth"]),
            data.text("by")?,
            data["locality"]
                .as_str()
                .map(|s| format!("  locality={s}"))
                .unwrap_or_default()
        )?;
    }
    let mut cols = vec![];
    if let Some(list) = args.get("select") {
        cols.extend(list.split(',').map(str::trim));
    } else if args.command == "scopes" {
        cols.extend(["name", "definitions"]);
        if data.text("by")? != "file" {
            cols.push("id");
        }
    } else {
        for k in [
            "metric",
            "label",
            "name",
            "value",
            "unit",
            "normalized",
            "status",
            "file",
            "line",
            "id",
        ] {
            if rows.iter().any(|row| row.get(k).is_some()) {
                cols.push(k);
            }
        }
        for row in rows {
            for key in row.as_object()?.keys() {
                if !cols.contains(&key.as_str()) {
                    cols.push(key);
                }
            }
        }
    }
    if !rows.is_empty() {
        writeln!(out, "{}", cols.join("\t"))?;
    }
    for row in rows {
        writeln!(
            out,
            "{}",
            cols.iter()
                .map(|&k| cell(&row[k]))
                .collect::<Vec<_>>()
                .join("\t")
        )?;
    }
    write!(out, "{} of {} results", rows.len(), data["total"])?;
    if let Some(next) = data["next_offset"].as_u64() {
        write!(out, "  next: --offset {next}")?;
    }
    writeln!(out)?;
    Ok(())
}

fn cell(value: &Value) -> String {
    match value {
        Value::Text(s) => s.replace(['\n', '\r', '\t'], " "),
        _ => value.to_string(),
    }
}
