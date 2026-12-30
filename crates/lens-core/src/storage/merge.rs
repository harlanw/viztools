use crate::{model::Report, object, Error, Result, Value};
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
pub struct ReportBuilder {
    crates: BTreeMap<String, Value>,
    functions: BTreeMap<String, Value>,
    instances: BTreeMap<String, BTreeMap<String, String>>,
    symbols: BTreeMap<String, u64>,
}

impl ReportBuilder {
    pub fn symbols(&mut self, nm: &str) {
        for line in nm.lines() {
            let mut tokens = line.split_whitespace().skip(1);
            if let (Some(bytes), Some("t" | "T" | "w" | "W"), Some(symbol)) =
                (tokens.next(), tokens.next(), tokens.next())
            {
                if let Ok(size) = u64::from_str_radix(bytes, 16) {
                    self.symbols.insert(symbol.into(), size);
                }
            }
        }
    }

    pub fn add(&mut self, shard: &Value, root: &Path) -> Result<()> {
        let id = shard.text("crate_id")?;
        let name = shard.text("name")?;
        let path = Path::new(shard.text("manifest")?);
        let directory = path.strip_prefix(root).unwrap_or(path);
        let directory = if directory.as_os_str().is_empty() {
            "."
        } else {
            directory
                .to_str()
                .ok_or_else(|| Error::report("Invalid manifest path"))?
        };
        self.crates.insert(
            id.into(),
            object!("id"=>id, "name"=>name, "directory"=>directory,
            "target"=>shard.text("target")?, "features"=>&shard["features"]),
        );
        for item in shard.rows("bodies")? {
            let mut row = item.clone();
            row.set("crate", name);
            row.set("crate_id", id);
            let total = row["macros"]
                .as_object()?
                .values()
                .try_fold(0_u64, |n, v| n.checked_add(v.as_u64()?))
                .ok_or_else(|| Error::report("Invalid macro counts"))?;
            row.set("macro_expressions", total);
            let key = item.text("id")?;
            if let Some(other) = self.functions.get(key) {
                if other != &row {
                    return Err(Error::report(format!("Conflicting definitions for {key}")));
                }
            } else {
                self.functions.insert(key.to_owned(), row);
            }
        }
        for item in shard.rows("instances")? {
            self.instances
                .entry(item.text("owner")?.into())
                .or_default()
                .insert(item.text("symbol")?.into(), item.text("instance")?.into());
        }
        Ok(())
    }

    pub fn finish(mut self, rustc: &str, binary: Option<&str>, mut build: Value) -> Result<Value> {
        if self.functions.is_empty() {
            return Err(Error::report("No workspace functions were compiled"));
        }
        let mut bodies = Vec::with_capacity(self.functions.len());
        for (id, mut function) in self.functions {
            let items = self.instances.remove(&id).unwrap_or_default();
            let instances = Value::array(items.into_iter().map(|(symbol, name)| {
                let size = self.symbols.get(&symbol).copied();
                object!("symbol"=>symbol, "instance"=>name, "linked_bytes"=>size)
            }));
            function.set("instances", instances);
            bodies.push(function);
        }
        bodies.sort_by(|a, b| {
            a["file"]
                .as_str()
                .cmp(&b["file"].as_str())
                .then(a["line"].as_u64().cmp(&b["line"].as_u64()))
                .then(a["name"].as_str().cmp(&b["name"].as_str()))
                .then(a["id"].as_str().cmp(&b["id"].as_str()))
        });
        build.as_object()?;
        build.set("crates", Value::array(self.crates.into_values()));
        Ok(
            object!("format"=>Report::FORMAT, "rustc"=>rustc, "binary"=>binary, "build"=>build, "bodies"=>bodies),
        )
    }
}
