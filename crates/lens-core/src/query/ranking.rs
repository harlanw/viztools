use super::{QueryEngine, Rows, Selection};
use crate::{
    analysis::Depth,
    metrics::{Measurement, Metric, Status},
    model::Definition,
    object, Error, Result, Value,
};
use std::{cmp::Ordering, collections::BTreeMap, str::FromStr};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Workspace,
    Crate,
    Module,
    File,
}

impl FromStr for Scope {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "workspace" => Ok(Self::Workspace),
            "crate" => Ok(Self::Crate),
            "module" => Ok(Self::Module),
            "file" => Ok(Self::File),
            _ => Err(Error::request(format!("Unknown scope {s}"))),
        }
    }
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Crate => "crate",
            Self::Module => "module",
            Self::File => "file",
        }
    }
    pub(crate) fn group(self, body: &Definition) -> (&str, &str) {
        match self {
            Self::Workspace => ("workspace", "workspace"),
            Self::Crate => (&body.crate_id, &body.crate_name),
            Self::File => (&body.site.file, &body.site.file),
            Self::Module => (&body.module_id, &body.module),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Linear,
    Sqrt,
    Log,
    Percentile,
}

impl FromStr for Scale {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "linear" => Ok(Self::Linear),
            "sqrt" => Ok(Self::Sqrt),
            "log" => Ok(Self::Log),
            "percentile" => Ok(Self::Percentile),
            _ => Err(Error::request(format!("Unknown scale {s}"))),
        }
    }
}

impl Scale {
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Sqrt => "sqrt",
            Self::Log => "log",
            Self::Percentile => "percentile",
        }
    }
    pub(crate) fn apply(self, n: f64, sorted: &[f64]) -> f64 {
        if n == 0.0 {
            return 0.0;
        }
        let max = sorted[sorted.len() - 1];
        match self {
            Self::Linear => n / max,
            Self::Sqrt => (n / max).sqrt(),
            Self::Log => n.ln_1p() / max.ln_1p(),
            Self::Percentile if sorted.len() == 1 => 1.0,
            Self::Percentile => {
                (sorted.partition_point(|&v| v <= n) - 1) as f64 / (sorted.len() - 1) as f64
            }
        }
    }
}

pub struct Blend {
    weights: BTreeMap<String, f64>,
}

impl Blend {
    pub fn new(weights: BTreeMap<String, f64>) -> Result<Self> {
        if !weights.values().any(|&v| v != 0.0) || weights.values().any(|v| !v.is_finite()) {
            return Err(Error::request(
                "Provide finite weights and at least one nonzero weight",
            ));
        }
        for name in weights.keys() {
            Metric::get(name)?;
        }
        Ok(Self { weights })
    }
    fn record(&self) -> Value {
        Value::Object(
            self.weights
                .iter()
                .map(|(k, w)| (k.clone(), (*w).into()))
                .collect(),
        )
    }
}

pub enum Target {
    Single(&'static Metric),
    Weighted(Blend),
}

pub struct Query {
    target: Target,
    pub by: Option<Scope>,
    pub depth: Depth,
    pub normalize: Option<Scope>,
    pub scale: Scale,
    pub ascending: bool,
}

impl Query {
    pub fn new(metric: &str) -> Result<Self> {
        Ok(Self::for_target(Target::Single(Metric::get(metric)?)))
    }
    pub fn blend(blend: Blend) -> Self {
        Self::for_target(Target::Weighted(blend))
    }
    fn for_target(target: Target) -> Self {
        Self {
            target,
            by: None,
            depth: Depth::Direct,
            normalize: None,
            scale: Scale::Linear,
            ascending: false,
        }
    }
    fn inputs(&self) -> Result<Vec<(&'static Metric, f64)>> {
        match &self.target {
            Target::Single(m) => Ok(vec![(*m, 1.0)]),
            Target::Weighted(b) => b
                .weights
                .iter()
                .filter(|(_, w)| **w != 0.0)
                .map(|(k, w)| Ok((Metric::get(k)?, *w)))
                .collect(),
        }
    }
}

struct Input {
    measurement: Measurement,
    comparison: Option<Comparison>,
}

struct Comparison {
    score: Option<f64>,
    maximum: Option<f64>,
    count: usize,
}

impl Input {
    fn score(&self) -> Option<f64> {
        self.comparison
            .as_ref()
            .map_or(self.measurement.value, |c| c.score)
    }
    fn record(&self) -> Value {
        let mut value = self.measurement.record();
        if let Some(c) = &self.comparison {
            value.set("normalized", c.score);
            value.set("maximum", c.maximum);
            value.set("comparison_count", c.count);
        }
        value
    }
}

struct Row {
    handle: Value,
    inputs: Vec<Input>,
    score: Option<f64>,
}

impl Row {
    fn finalize(&mut self, specs: &[(&Metric, f64)], blend: bool) -> Result<Status> {
        if !blend {
            let input = &self.inputs[0];
            self.score = input.score();
            self.handle.extend(input.record());
            return Ok(input.measurement.status);
        }
        let mut scores = Value::object();
        let mut status = Status::Exact;
        let mut sum = Some(0.0);
        for (input, (metric, weight)) in self.inputs.iter().zip(specs) {
            scores.set(metric.key, input.record());
            status = status.max(input.measurement.status);
            sum = sum.zip(input.score()).map(|(s, n)| s + weight * n);
        }
        if sum.is_some_and(|n| !n.is_finite()) {
            return Err(Error::request("Blend score overflow"));
        }
        self.score = sum;
        self.handle
            .extend(object!("inputs"=>scores,"value"=>sum,"status"=>status.label()));
        if sum.is_none() {
            self.handle.set("reason", "missing blend input");
        }
        Ok(status)
    }
}

struct Normalizer<'a> {
    groups: BTreeMap<&'a str, Vec<usize>>,
    scale: Scale,
}

impl Normalizer<'_> {
    fn apply(self, rows: &mut [Row], columns: usize) {
        for indexes in self.groups.values() {
            for col in 0..columns {
                let mut values: Vec<_> = indexes
                    .iter()
                    .filter_map(|&i| rows[i].inputs[col].measurement.value)
                    .collect();
                values.sort_by(f64::total_cmp);
                for &index in indexes {
                    let input = &mut rows[index].inputs[col];
                    input.comparison = Some(Comparison {
                        score: input
                            .measurement
                            .value
                            .map(|v| self.scale.apply(v, &values)),
                        maximum: values.last().copied(),
                        count: values.len(),
                    });
                }
            }
        }
    }
}

impl QueryEngine<'_> {
    pub fn rank(&self, filter: &Selection, query: &Query) -> Result<Rows> {
        let specs = query.inputs()?;
        let norm = query
            .normalize
            .or((query.scale != Scale::Linear).then_some(Scope::Workspace));
        if query.depth != Depth::Direct && specs.iter().any(|(spec, _)| !spec.inclusive) {
            return Err(Error::request(
                "Depth and locality metrics require --depth 0",
            ));
        }
        if query.by.is_some() && norm.is_some_and(|scope| scope != Scope::Workspace) {
            return Err(Error::request(
                "Group totals can be compared using --normalize workspace",
            ));
        }
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for b in self.select(filter) {
            let key = match query.by {
                Some(scope) => scope.group(b),
                None => (b.id.as_str(), b.name.as_str()),
            };
            groups.entry(key).or_default().push(b);
        }
        let mut normalizer = Normalizer {
            groups: BTreeMap::new(),
            scale: query.scale,
        };
        let mut rows = Vec::with_capacity(groups.len());
        for ((id, label), roots) in groups {
            let mut handle = if query.by.is_some() {
                object!("id"=>id,"name"=>label)
            } else {
                roots[0].identity()
            };
            let population = self.workspace.population(&roots, query.depth);
            if query.by.is_some() || query.depth != Depth::Direct {
                handle.set("coverage", population.coverage());
            }
            if let Some(scope) = norm {
                let (group, name) = scope.group(roots[0]);
                handle.set("comparison_group", name);
                normalizer.groups.entry(group).or_default().push(rows.len());
            }
            let inputs = specs
                .iter()
                .map(|(spec, _)| {
                    Ok(Input {
                        measurement: self.metrics.measure(&population, spec)?,
                        comparison: None,
                    })
                })
                .collect::<Result<_>>()?;
            rows.push(Row {
                handle,
                inputs,
                score: None,
            });
        }
        normalizer.apply(&mut rows, specs.len());
        let blend = matches!(query.target, Target::Weighted(_));
        let mut counts = BTreeMap::new();
        for row in &mut rows {
            let status = row.finalize(&specs, blend)?;
            *counts.entry(status.label()).or_insert(0_usize) += 1;
        }
        rows.sort_by(|a, b| {
            match (a.score, b.score) {
                (None, None) => Ordering::Equal,
                (None, _) => Ordering::Greater,
                (_, None) => Ordering::Less,
                (Some(x), Some(y)) if query.ascending => x.total_cmp(&y),
                (Some(x), Some(y)) => y.total_cmp(&x),
            }
            .then_with(|| a.handle["name"].as_str().cmp(&b.handle["name"].as_str()))
            .then_with(|| a.handle["id"].as_str().cmp(&b.handle["id"].as_str()))
        });
        let mut metadata = object!(
            "metric"=>if blend {"blend"} else {specs[0].0.key},
            "label"=>if blend {"Blend"} else {specs[0].0.label},
            "unit"=>if blend {"score"} else {specs[0].0.unit},
            "depth"=>query.depth.value(), "by"=>query.by.map_or("function",Scope::label),
            "normalize"=>norm.map(Scope::label), "scale"=>norm.map(|_| query.scale.label()),
            "order"=>if query.ascending {"asc"} else {"desc"},
            "sort_key"=>if norm.is_some() && !blend {"normalized"} else {"value"},
            "availability"=>Value::Object(counts.into_iter().map(|(k,n)| (k.into(),n.into())).collect())
        );
        if let Target::Weighted(b) = &query.target {
            metadata.set("weights", b.record());
        }
        if specs.iter().any(|(m, _)| m.is_locality()) {
            metadata.set("locality", self.metrics.locality().label());
        }
        Ok(Rows {
            metadata,
            results: rows.into_iter().map(|r| r.handle).collect(),
        })
    }
}
