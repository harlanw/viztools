mod ranking;
mod selection;
pub use ranking::{Blend, Query, Scale, Scope};
pub use selection::Selection;

use crate::{
    analysis::{Depth, Workspace},
    metrics::{Locality, Metric, MetricEngine, METRICS},
    model::Definition,
    object, Error, Result, Value,
};
use std::collections::{BTreeMap, HashSet};

pub struct Rows {
    pub metadata: Value,
    pub results: Vec<Value>,
}

pub struct QueryEngine<'a> {
    pub workspace: &'a Workspace,
    pub metrics: MetricEngine<'a>,
}

impl<'a> QueryEngine<'a> {
    pub fn new(workspace: &'a Workspace) -> Self {
        Self {
            workspace,
            metrics: MetricEngine::new(workspace),
        }
    }

    pub fn with_locality(mut self, locality: Locality) -> Self {
        self.metrics = self.metrics.with_locality(locality);
        self
    }

    pub fn summary(&self, filter: &Selection) -> Result<Value> {
        let report = self.workspace.report();
        let roots = self.select(filter);
        let mut dispatch = BTreeMap::new();
        let mut linked = 0_usize;
        for c in roots.iter().flat_map(|b| &b.calls) {
            *dispatch.entry(c.dispatch.label()).or_insert(0_usize) += 1;
            linked += usize::from(self.workspace.target(c).is_some());
        }
        let calls = dispatch.values().sum::<usize>();
        let dispatch = Value::Object(
            dispatch
                .into_iter()
                .map(|(k, n)| (k.into(), n.into()))
                .collect(),
        );
        Ok(object!(
            "definitions"=>roots.len(), "rustc"=>&report.rustc, "binary"=>report.binary.as_deref(),
            "build"=>&report.build,
            "crates"=>roots.iter().map(|b| &b.crate_id).collect::<HashSet<_>>().len(),
            "files"=>roots.iter().map(|b| &b.site.file).collect::<HashSet<_>>().len(),
            "modules"=>roots.iter().map(|b| &b.module_id).collect::<HashSet<_>>().len(),
            "expressions"=>roots.iter().try_fold(0_u64, |sum,b| sum.checked_add(b.expressions)).ok_or_else(|| Error::report("Expression count exceeds u64"))?,
            "macro_expressions"=>roots.iter().try_fold(0_u64, |sum,b| sum.checked_add(b.macro_expressions)).ok_or_else(|| Error::report("Macro count exceeds u64"))?,
            "macro_only"=>roots.iter().filter(|b| b.macro_only()).count(),
            "clone_sites"=>roots.iter().map(|b| b.clones.len()).sum::<usize>(),
            "monomorphizations"=>roots.iter().flat_map(|b| &b.instances).map(|i| &i.symbol).collect::<HashSet<_>>().len(),
            "calls"=>calls, "linked_calls"=>linked, "dispatch"=>dispatch
        ))
    }

    pub fn inspect(&self, body: &Definition) -> Result<Value> {
        let population = self.workspace.population(&[body], Depth::Direct);
        let mut measurements = Value::object();
        for spec in METRICS {
            let mut row = self.metrics.measure(&population, spec)?.record();
            row.set("label", spec.label);
            row.set("unit", spec.unit);
            measurements.set(spec.key, row);
        }
        let mut info = body.identity();
        info.extend(object!(
            "macro_only"=>body.macro_only(), "macros"=>body.macro_counts(),
            "distinct_targets"=>body.calls.iter().filter_map(|c| c.target.as_ref()).collect::<HashSet<_>>().len(),
            "linked_calls"=>body.calls.iter().filter(|c| self.workspace.target(c).is_some()).count(),
            "caller_sites"=>self.workspace.callers(&body.id).count(), "measurements"=>measurements
        ));
        Ok(info)
    }

    pub fn explain(&self, body: &Definition, spec: &Metric, depth: Depth) -> Result<Rows> {
        if !spec.inclusive && depth != Depth::Direct {
            return Err(Error::request(format!(
                "{} only supports direct measurements",
                spec.key
            )));
        }
        let pop = self.workspace.population(&[body], depth);
        let (measurement, results) = self.metrics.explain(&pop, spec)?;
        Ok(Rows {
            metadata: object!("function"=>body.identity(), "metric"=>spec.describe(),
            "measurement"=>measurement.record(), "depth"=>depth.value(), "coverage"=>pop.coverage()),
            results,
        })
    }

    pub fn calls(&self, body: &Definition, incoming: bool) -> Rows {
        let mut sites: Vec<_> = if incoming {
            self.workspace
                .callers(&body.id)
                .map(|(caller, c)| (caller, c, Some(caller)))
                .collect()
        } else {
            body.calls
                .iter()
                .map(|c| (body, c, self.workspace.target(c)))
                .collect()
        };
        sites.sort_by_key(|(b, c, _)| (&c.site.file, c.site.line, c.site.column, &b.id));
        let results = sites
            .into_iter()
            .map(|(caller, c, peer)| {
                let mut item = c.record(&caller.id);
                item.set("linked", peer.is_some());
                item.set("peer", peer.map(Definition::identity));
                item
            })
            .collect();
        Rows {
            metadata: object!("function"=>body.identity()),
            results,
        }
    }

    pub fn shared(
        &self,
        body: &Definition,
        field: Option<&str>,
        exclude_macro_only: bool,
    ) -> Result<Rows> {
        let results = self
            .workspace
            .shared(body, field)?
            .into_iter()
            .filter(|o| !exclude_macro_only || !o.peer.macro_only())
            .map(|o| {
                let mut item = o.peer.identity();
                item.set("overlap", o.fields.len());
                item.set(
                    "fields",
                    Value::array(
                        o.fields
                            .iter()
                            .map(|f| object!("field_id"=>&f.id, "field"=>&f.name)),
                    ),
                );
                item
            })
            .collect();
        Ok(Rows {
            metadata: object!("function"=>body.identity()),
            results,
        })
    }
}
