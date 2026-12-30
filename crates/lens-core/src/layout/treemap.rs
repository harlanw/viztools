use super::hierarchy;
use crate::{
    analysis::{Depth, Workspace},
    metrics::{Locality, Measurement, Metric, Status},
    model::Definition,
    query::{QueryEngine, Scale, Scope, Selection},
    Error, Result,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub struct Tile<'a> {
    pub rect: Rect,
    pub body: &'a Definition,
}

pub struct Region<'a> {
    pub rect: Rect,
    pub level: usize,
    pub crate_name: &'a str,
}

pub struct CrateRegion<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub expressions: f64,
    pub rect: Rect,
    bodies: Vec<&'a Definition>,
}

pub struct Treemap<'a> {
    engine: QueryEngine<'a>,
    pub tiles: Vec<Tile<'a>>,
    pub regions: Vec<Region<'a>>,
    pub selected: usize,
}

pub struct Sample {
    pub measurement: Measurement,
    pub value: Option<f64>,
    pub score: Option<f64>,
}

pub struct Series {
    pub metric: &'static Metric,
    pub locality: Option<Locality>,
    pub samples: Vec<Sample>,
    pub per_100: bool,
    pub maximum: Option<f64>,
    pub partial: usize,
    pub unavailable: usize,
}

impl Series {
    pub fn unit(&self) -> String {
        if self.per_100 {
            format!("{} per 100 expr.", self.metric.unit)
        } else {
            self.metric.unit.into()
        }
    }
}

impl<'a> Treemap<'a> {
    pub fn with_locality(mut self, locality: Locality) -> Self {
        self.engine = self.engine.with_locality(locality);
        self
    }

    pub fn fit(
        workspace: &'a Workspace,
        selection: &Selection,
        width: f64,
        height: f64,
    ) -> Result<Self> {
        Self::fit_with_crates(workspace, selection, width, height, |_| Ok(()))
    }

    pub fn fit_with_crates(
        workspace: &'a Workspace,
        selection: &Selection,
        width: f64,
        height: f64,
        arrange: impl FnOnce(&mut [CrateRegion<'a>]) -> Result<()>,
    ) -> Result<Self> {
        let bounds = Rect {
            x: 0.,
            y: 0.,
            width,
            height,
        };
        if !bounds.valid_size() {
            return Err(Error::request(
                "Treemap dimensions must be positive and finite",
            ));
        }
        let engine = QueryEngine::new(workspace);
        let mut bodies = engine.select(selection);
        let selected = bodies.len();
        bodies.retain(|b| b.expressions > 0);
        if bodies.is_empty() {
            return Err(Error::new(
                "empty_selection",
                "No functions with expressions matched the selection",
            ));
        }
        let mut map = Self {
            engine,
            tiles: Vec::with_capacity(bodies.len()),
            regions: vec![],
            selected,
        };
        let mut nodes = Node::group(bodies, 0);
        let mut crates = Vec::with_capacity(nodes.len());
        bounds.squarify(&mut nodes, |node, rect| {
            crates.push(CrateRegion {
                id: node.key,
                name: &node.members[0].crate_name,
                expressions: node.weight,
                rect,
                bodies: std::mem::take(&mut node.members),
            });
        });
        arrange(&mut crates)?;
        for region in crates {
            let r = region.rect;
            if !r.x.is_finite() || !r.y.is_finite() || !r.valid_size() {
                return Err(Error::request("Invalid crate bounds"));
            }
            map.partition(region.bodies, r, 1);
        }
        Ok(map)
    }

    fn partition(&mut self, bodies: Vec<&'a Definition>, bounds: Rect, level: usize) {
        let crate_name = &bodies[0].crate_name;
        let mut nodes = Node::group(bodies, level);
        bounds.squarify(&mut nodes, |node, rect| {
            let first = node.members[0];
            if level == hierarchy(first).len() {
                self.tiles.push(Tile { rect, body: first });
            } else {
                self.partition(std::mem::take(&mut node.members), rect, level + 1);
            }
        });
        self.regions.push(Region {
            rect: bounds,
            level: level - 1,
            crate_name,
        });
    }

    pub fn series(
        &self,
        metric: &'static Metric,
        scope: Scope,
        scale: Scale,
        per_100: bool,
    ) -> Result<Series> {
        let per_100 = per_100 && metric.supports_rate();
        let mut samples = Vec::with_capacity(self.tiles.len());
        let mut groups = BTreeMap::<&str, Vec<usize>>::new();
        let (mut partial, mut unavailable) = (0, 0);
        let mut maximum = None::<f64>;
        for tile in &self.tiles {
            let body = tile.body;
            let pop = self.engine.workspace.population(&[body], Depth::Direct);
            let measurement = self.engine.metrics.measure(&pop, metric)?;
            let value = measurement.value.map(|n| {
                if per_100 {
                    100. * n / body.expressions as f64
                } else {
                    n
                }
            });
            if let Some(n) = value {
                maximum = Some(maximum.map_or(n, |m| m.max(n)));
            }
            partial += usize::from(measurement.status == Status::Partial);
            unavailable += usize::from(measurement.status == Status::Unavailable);
            groups
                .entry(scope.group(body).0)
                .or_default()
                .push(samples.len());
            samples.push(Sample {
                measurement,
                value,
                score: None,
            });
        }
        for indexes in groups.values() {
            let mut values: Vec<_> = indexes.iter().filter_map(|&i| samples[i].value).collect();
            values.sort_by(f64::total_cmp);
            for &i in indexes {
                samples[i].score = samples[i].value.map(|n| scale.apply(n, &values));
            }
        }
        Ok(Series {
            metric,
            locality: metric
                .is_locality()
                .then_some(self.engine.metrics.locality()),
            samples,
            per_100,
            maximum,
            partial,
            unavailable,
        })
    }
}

struct Node<'a> {
    key: &'a str,
    weight: f64,
    members: Vec<&'a Definition>,
}

impl<'a> Node<'a> {
    fn group(bodies: Vec<&'a Definition>, level: usize) -> Vec<Self> {
        let mut groups = BTreeMap::<&str, Vec<_>>::new();
        for b in bodies {
            let path = hierarchy(b);
            let key = path.get(level).copied().unwrap_or(&b.id);
            groups.entry(key).or_default().push(b);
        }
        let mut nodes: Vec<_> = groups
            .into_iter()
            .map(|(key, members)| Node {
                key,
                weight: members.iter().map(|b| b.expressions as f64).sum(),
                members,
            })
            .collect();
        nodes.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.key.cmp(b.key)));
        nodes
    }
}

impl Rect {
    fn valid_size(self) -> bool {
        self.width > 0. && self.height > 0. && (self.width * self.height).is_finite()
    }

    fn squarify<'a>(mut self, nodes: &mut [Node<'a>], mut place: impl FnMut(&mut Node<'a>, Rect)) {
        let area = self.width * self.height / nodes.iter().map(|n| n.weight).sum::<f64>();
        let mut start = 0;
        while start < nodes.len() {
            let vertical = self.width >= self.height;
            let side = self.width.min(self.height);
            let largest = nodes[start].weight * area;
            let (mut sum, mut worst, mut end) = (0., f64::INFINITY, start);
            while end < nodes.len() {
                let next = nodes[end].weight * area;
                let combined = sum + next;
                let ratio = (side * side * largest / (combined * combined))
                    .max(combined * combined / (side * side * next));
                if end > start && ratio > worst {
                    break;
                }
                sum = combined;
                worst = ratio;
                end += 1;
            }
            let thickness = sum / side;
            let mut offset = 0.;
            for node in &mut nodes[start..end] {
                let length = node.weight * area / thickness;
                let rect = if vertical {
                    Rect {
                        x: self.x,
                        y: self.y + offset,
                        width: thickness,
                        height: length,
                    }
                } else {
                    Rect {
                        x: self.x + offset,
                        y: self.y,
                        width: length,
                        height: thickness,
                    }
                };
                place(node, rect);
                offset += length;
            }
            if vertical {
                self.x += thickness;
                self.width -= thickness;
            } else {
                self.y += thickness;
                self.height -= thickness;
            }
            start = end;
        }
    }
}
