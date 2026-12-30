mod calls;
mod catalog;
mod events;
mod structure;

pub use calls::Locality;
use catalog::Source;
pub use catalog::{Metric, Reduction, METRICS};

use crate::{
    analysis::{Population, Workspace},
    model::{Definition, Report},
    object, Error, Result, Value,
};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Status {
    Exact,
    Estimate,
    Partial,
    Unavailable,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Estimate => "estimate",
            Self::Partial => "partial",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug)]
pub struct Measurement {
    pub value: Option<f64>,
    pub status: Status,
    pub known: usize,
    pub total: usize,
    pub ratio: Option<(u64, u64)>,
    pub locality: Option<Locality>,
    pub reason: Option<String>,
    count: Option<u64>,
}

impl Measurement {
    pub fn scalar(&self) -> Value {
        self.count.map_or_else(|| self.value.into(), Value::UInt)
    }
    pub fn record(&self) -> Value {
        let mut row = object!("value"=>self.scalar(), "status"=>self.status.label(),
                              "known"=>self.known, "total"=>self.total);
        if let Some((num, den)) = self.ratio {
            row.set("numerator", num);
            row.set("denominator", den);
        }
        if let Some(mode) = self.locality {
            row.set("locality", mode.label());
            row.set("excluded", self.total - self.known);
        }
        if let Some(reason) = &self.reason {
            row.set("reason", reason);
        }
        row
    }
}

struct Reducer<'a> {
    metric: &'a Metric,
    population: &'a Population<'a>,
    amount: u64,
    total: usize,
    known: usize,
    seen: HashSet<&'a str>,
    evidence: Option<Vec<Value>>,
}

impl<'a> Reducer<'a> {
    fn push(
        &mut self,
        owner: &Definition,
        amount: Option<u64>,
        evidence: impl FnOnce() -> Value,
    ) -> Result<()> {
        self.total += 1;
        if let Some(n) = amount {
            self.known += 1;
            self.amount = match self.metric.reduction {
                Reduction::Max => self.amount.max(n),
                _ => self
                    .amount
                    .checked_add(n)
                    .ok_or_else(|| Error::report("Metric sum exceeds u64"))?,
            };
        }
        if let Some(rows) = &mut self.evidence {
            let mut row = object!("owner"=>&owner.id, "name"=>&owner.name,
                                  "amount"=>amount, "evidence"=>evidence());
            let via = self.population.path(&owner.id);
            if !via.is_empty() {
                row.set("via", via);
            }
            if self.metric.reduction == Reduction::Ratio {
                row.set("denominator", amount.map(|_| 1_u64));
            }
            rows.push(row);
        }
        Ok(())
    }

    fn push_distinct(
        &mut self,
        owner: &Definition,
        key: &'a str,
        amount: Option<u64>,
        evidence: impl FnOnce() -> Value,
    ) -> Result<()> {
        if self.seen.insert(key) {
            self.push(owner, amount, evidence)?;
        }
        Ok(())
    }

    fn finish(&self, report: &Report, locality: Locality) -> Measurement {
        let is_ratio = self.metric.reduction == Reduction::Ratio;
        let linked = self.metric.requires_binary();
        let mut result = Measurement {
            value: None,
            count: None,
            status: Status::Unavailable,
            known: self.known,
            total: self.total,
            ratio: None,
            locality: self.metric.is_locality().then_some(locality),
            reason: None,
        };
        result.reason = if self.population.bodies.is_empty() {
            Some("empty selection".into())
        } else if linked && report.binary.is_none() {
            Some("no selected binary".into())
        } else if self.known == 0 && result.locality.is_some() {
            result.ratio = Some((0, 0));
            Some(
                match locality {
                    Locality::Workspace => "no calls linked to workspace definitions",
                    Locality::Classified => "no classified calls",
                }
                .into(),
            )
        } else if self.known == 0 && (self.total != 0 || linked) {
            Some("no known contributions".into())
        } else if is_ratio && self.known == 0 {
            result.ratio = Some((self.amount, 0));
            Some("no denominator".into())
        } else {
            None
        };
        if result.reason.is_some() {
            return result;
        }
        result.status = if self.known != self.total || self.population.boundary > 0 {
            Status::Partial
        } else if self.metric.estimate {
            Status::Estimate
        } else {
            Status::Exact
        };
        result.value = Some(if is_ratio {
            result.ratio = Some((self.amount, self.known as u64));
            100.0 * self.amount as f64 / self.known as f64
        } else {
            result.count = Some(self.amount);
            self.amount as f64
        });
        result
    }
}

#[derive(Clone, Copy)]
pub struct MetricEngine<'a> {
    workspace: &'a Workspace,
    locality: Locality,
}

impl<'a> MetricEngine<'a> {
    pub fn new(workspace: &'a Workspace) -> Self {
        Self {
            workspace,
            locality: Locality::default(),
        }
    }

    pub fn with_locality(self, locality: Locality) -> Self {
        Self { locality, ..self }
    }

    pub fn locality(&self) -> Locality {
        self.locality
    }

    pub fn measure(&self, population: &Population, metric: &Metric) -> Result<Measurement> {
        self.evaluate(population, metric, false).map(|(m, _)| m)
    }

    pub fn explain(
        &self,
        population: &Population,
        metric: &Metric,
    ) -> Result<(Measurement, Vec<Value>)> {
        self.evaluate(population, metric, true)
    }

    fn evaluate(
        &self,
        population: &Population,
        metric: &Metric,
        explain: bool,
    ) -> Result<(Measurement, Vec<Value>)> {
        let report = self.workspace.report();
        let mut reducer = Reducer {
            population,
            metric,
            amount: 0,
            total: 0,
            known: 0,
            seen: HashSet::new(),
            evidence: explain.then(Vec::new),
        };
        for &body in &population.bodies {
            self.contribute(body, &mut reducer)?;
        }
        Ok((
            reducer.finish(report, self.locality),
            reducer.evidence.unwrap_or_default(),
        ))
    }

    fn contribute<'b>(&self, body: &'b Definition, out: &mut Reducer<'b>) -> Result<()> {
        match out.metric.source {
            Source::Structure(metric) => metric.collect(body, out),
            Source::Calls(metric) => metric.collect(body, self.workspace, self.locality, out),
            Source::Events(metric) => metric.collect(body, out.metric.events, out),
            Source::Instances(metric) => metric.collect(body, out),
        }
    }
}
