use crate::{model::*, object, Error, Result, Value};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Depth {
    #[default]
    Direct,
    Hops(usize),
    All,
}

impl Depth {
    pub fn value(self) -> Value {
        match self {
            Self::Direct => 0_usize.into(),
            Self::Hops(n) => n.into(),
            Self::All => "all".into(),
        }
    }

    fn expands(self, distance: usize) -> bool {
        match self {
            Self::Direct => false,
            Self::Hops(n) => distance < n,
            Self::All => true,
        }
    }
}

#[derive(Default)]
pub struct CallGraph {
    incoming: HashMap<String, Vec<(usize, usize)>>,
}

#[derive(Default)]
pub struct FieldIndex {
    users: HashMap<String, Vec<usize>>,
}

pub struct Workspace {
    report: Report,
    by_id: HashMap<String, usize>,
    graph: CallGraph,
    fields: FieldIndex,
}

impl Workspace {
    pub fn new(report: Report) -> Result<Self> {
        let mut by_id = HashMap::new();
        let mut graph = CallGraph::default();
        let mut fields = FieldIndex::default();
        for (index, body) in report.bodies.iter().enumerate() {
            if by_id.insert(body.id.clone(), index).is_some() {
                return Err(Error::report(format!(
                    "Duplicate definition ID {}",
                    body.id
                )));
            }
            for (i, call) in body.calls.iter().enumerate() {
                if let Some(target) = &call.target {
                    graph
                        .incoming
                        .entry(target.clone())
                        .or_default()
                        .push((index, i));
                }
            }
            for field in &body.fields {
                let users = fields.users.entry(field.id.clone()).or_default();
                if users.last() != Some(&index) {
                    users.push(index);
                }
            }
        }
        Ok(Self {
            report,
            by_id,
            graph,
            fields,
        })
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn get(&self, id: &str) -> Option<&Definition> {
        self.by_id.get(id).map(|&i| &self.report.bodies[i])
    }

    pub fn target(&self, call: &CallSite) -> Option<&Definition> {
        self.get(call.target.as_deref()?)
    }

    pub fn resolve(&self, id: Option<&str>, symbol: Option<&str>) -> Result<&Definition> {
        self.resolve_where(id, symbol, |_| true)
    }

    pub(crate) fn resolve_where(
        &self,
        id: Option<&str>,
        symbol: Option<&str>,
        matches_scope: impl Fn(&Definition) -> bool,
    ) -> Result<&Definition> {
        let symbol = match (id, symbol) {
            (Some(key), None) => {
                return self
                    .get(key)
                    .filter(|b| matches_scope(b))
                    .ok_or_else(|| Error::new("not_found", format!("No definition with id {key}")))
            }
            (None, Some(s)) => s,
            _ => return Err(Error::request("Provide exactly one of --id and --symbol")),
        };
        let candidates = || self.report.bodies.iter().filter(|b| matches_scope(b));
        let mut matches: Vec<_> = candidates()
            .filter(|b| {
                b.name == symbol
                    || symbol
                        .strip_prefix(&b.crate_name)
                        .and_then(|tail| tail.strip_prefix("::"))
                        == Some(&b.name)
            })
            .collect();
        if matches.is_empty() {
            let suffix = format!("::{symbol}");
            matches.extend(candidates().filter(|b| b.name.ends_with(&suffix)));
        }
        match matches.as_slice() {
            [] => Err(Error::new(
                "not_found",
                format!("No definition matches {symbol}"),
            )),
            [body] => Ok(body),
            _ => {
                let mut err = Error::new("ambiguous_symbol", "Ambiguous symbol, use --id");
                err.details.set("total", matches.len());
                err.details.set(
                    "candidates",
                    Value::array(matches.iter().take(10).map(|b| b.identity())),
                );
                Err(err)
            }
        }
    }

    pub fn callers(&self, id: &str) -> impl Iterator<Item = (&Definition, &CallSite)> {
        self.graph
            .incoming
            .get(id)
            .into_iter()
            .flatten()
            .map(|&(caller, offset)| {
                let body = &self.report.bodies[caller];
                (body, &body.calls[offset])
            })
    }

    pub fn shared<'a>(
        &'a self,
        body: &'a Definition,
        field: Option<&str>,
    ) -> Result<Vec<Overlap<'a>>> {
        let mut peers = HashMap::<usize, Vec<&Field>>::new();
        let mut selected = HashSet::new();
        for f in &body.fields {
            if field.is_some_and(|s| s != f.id && s != f.name) || !selected.insert(&f.id) {
                continue;
            }
            for &idx in self.fields.users.get(&f.id).into_iter().flatten() {
                if self.report.bodies[idx].id != body.id {
                    peers.entry(idx).or_default().push(f);
                }
            }
        }
        if field.is_some() && selected.is_empty() {
            return Err(Error::new(
                "not_found",
                "Field not present on the selected definition",
            ));
        }
        let mut result: Vec<_> = peers
            .into_iter()
            .map(|(idx, mut fields)| {
                fields.sort_by_key(|f| &f.id);
                Overlap {
                    peer: &self.report.bodies[idx],
                    fields,
                }
            })
            .collect();
        result.sort_by_key(|o| (std::cmp::Reverse(o.fields.len()), &o.peer.name, &o.peer.id));
        Ok(result)
    }

    pub fn population<'a>(&'a self, roots: &[&'a Definition], depth: Depth) -> Population<'a> {
        let mut seen = HashSet::new();
        let bodies: Vec<_> = if roots.len() <= 1 && !depth.expands(0) {
            roots.to_vec()
        } else {
            roots
                .iter()
                .copied()
                .filter(|b| seen.insert(b.id.as_str()))
                .collect()
        };
        let mut pop = Population {
            roots: bodies.len(),
            bodies,
            followed: 0,
            boundary: 0,
            via: HashMap::new(),
        };
        if !depth.expands(0) {
            return pop;
        }
        let mut queue: VecDeque<_> = pop.bodies.iter().map(|&b| (b, 0)).collect();
        while let Some((caller, distance)) = queue.pop_front() {
            if !depth.expands(distance) {
                continue;
            }
            for call in &caller.calls {
                let Some(target) = self.target(call) else {
                    pop.boundary += 1;
                    continue;
                };
                pop.followed += 1;
                if seen.insert(&target.id) {
                    pop.bodies.push(target);
                    pop.via.insert(&target.id, (&caller.id, &call.site));
                    queue.push_back((target, distance + 1));
                }
            }
        }
        pop
    }
}

pub struct Overlap<'a> {
    pub peer: &'a Definition,
    pub fields: Vec<&'a Field>,
}

pub struct Population<'a> {
    pub bodies: Vec<&'a Definition>,
    pub roots: usize,
    pub followed: usize,
    pub boundary: usize,
    via: HashMap<&'a str, (&'a str, &'a Site)>,
}

impl Population<'_> {
    pub fn coverage(&self) -> Value {
        object!("roots"=>self.roots, "definitions"=>self.bodies.len(),
                "followed_sites"=>self.followed, "unlinked_sites"=>self.boundary)
    }

    pub fn path(&self, owner: &str) -> Vec<Value> {
        let mut path = Vec::new();
        let mut current = owner;
        while let Some(&(from, site)) = self.via.get(current) {
            let mut step = site.record();
            step.set("from", from);
            step.set("to", current);
            path.push(step);
            current = from;
        }
        path.reverse();
        path
    }
}
