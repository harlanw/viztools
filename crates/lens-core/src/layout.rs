mod treemap;
pub use treemap::{CrateRegion, Rect, Region, Sample, Series, Tile, Treemap};

use crate::{
    analysis::{Depth, Workspace},
    metrics::{Locality, Metric, MetricEngine, Status, METRICS},
    model::{CloneSite, Definition, Event, Field, Instance},
    object, Result, Value,
};

fn hierarchy(b: &Definition) -> [&str; 3] {
    [&b.crate_id, &b.module_id, &b.site.file]
}

pub struct MapSnapshot<'a> {
    workspace: &'a Workspace,
    engine: MetricEngine<'a>,
}

impl<'a> MapSnapshot<'a> {
    pub fn new(workspace: &'a Workspace) -> Self {
        Self {
            workspace,
            engine: MetricEngine::new(workspace),
        }
    }

    pub fn with_locality(mut self, locality: Locality) -> Self {
        self.engine = self.engine.with_locality(locality);
        self
    }

    fn leaf(&self, b: &Definition) -> Result<Value> {
        let population = self.workspace.population(&[b], Depth::Direct);
        let mut values = Value::object();
        let mut locality = Value::object();
        let mut partial = vec![];
        for metric in METRICS {
            let m = self.engine.measure(&population, metric)?;
            values.set(metric.key, m.scalar());
            if let Some(mode) = m.locality {
                let other = match mode {
                    Locality::Workspace => Locality::Classified,
                    Locality::Classified => Locality::Workspace,
                };
                let alternate = self
                    .engine
                    .with_locality(other)
                    .measure(&population, metric)?;
                locality.set(
                    metric.key,
                    object!(mode.label()=>m.record(), other.label()=>alternate.record()),
                );
            }
            if m.status == Status::Partial {
                partial.push(metric.key);
            }
        }
        let mut item = b.identity();
        item.extend(object!(
            "hierarchy"=>Value::array(hierarchy(b)), "crate_id"=>&b.crate_id, "module_id"=>&b.module_id,
            "expressions"=>b.expressions, "macroOnly"=>b.macro_only(), "macros"=>b.macro_counts(),
            "values"=>values, "partial"=>partial, "locality"=>locality,
            "fields"=>Value::array(b.fields.iter().map(Field::record)),
            "instances"=>Value::array(b.instances.iter().map(Instance::record)),
            "clones"=>Value::array(b.clones.iter().map(CloneSite::record)),
            "calls"=>Value::array(b.calls.iter().map(|c| {
                let mut call = c.record(&b.id);
                call.set("linked", self.workspace.target(c).is_some());
                call
            })),
            "events"=>Value::array(b.events.iter().map(Event::record))
        ));
        Ok(item)
    }

    pub fn record(&self) -> Result<Value> {
        self.record_for(&self.workspace.report().bodies)
    }

    pub fn record_for(
        &self,
        definitions: impl IntoIterator<Item = &'a Definition>,
    ) -> Result<Value> {
        let report = self.workspace.report();
        let bodies = definitions
            .into_iter()
            .map(|b| self.leaf(b))
            .collect::<Result<Vec<_>>>()?;
        Ok(
            object!("bodies"=>bodies, "metrics"=>Value::array(METRICS.iter().map(Metric::describe)),
                   "locality"=>self.engine.locality().label(),
                   "rustc"=>&report.rustc, "binary"=>report.binary.as_deref()),
        )
    }
}
