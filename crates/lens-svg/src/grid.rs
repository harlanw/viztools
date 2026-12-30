use lens_core::layout::{CrateRegion, Rect};

const GAP: f64 = 16.;
const MIN_WIDTH: f64 = 300.;
const MIN_HEIGHT: f64 = 150.;
const BASE_AREA: f64 = 60_000.;
pub const HEADING: f64 = 34.;

pub struct Panel<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub share: f64,
    pub rect: Rect,
}

pub struct Grid<'a> {
    pub panels: Vec<Panel<'a>>,
    pub height: f64,
}

impl<'a> Grid<'a> {
    pub fn fit(crates: &mut [CrateRegion<'a>], width: f64, height: f64, labels: bool) -> Self {
        let total: f64 = crates.iter().map(|c| c.expressions).sum();
        let areas: Vec<_> = crates
            .iter()
            .map(|c| BASE_AREA * (1. + 3. * (c.expressions / total).sqrt()))
            .collect();

        let mut rows = Vec::new();
        let mut start = 0;
        while start < areas.len() {
            let mut end = start + 1;
            let mut usable = width;
            let mut sum = areas[start];
            while end < areas.len() {
                let next = areas[end];
                let h = (sum + next) / (usable - GAP);
                if next / h < MIN_WIDTH.max(1.5 * h) {
                    break;
                }
                sum += next;
                usable -= GAP;
                end += 1;
            }
            if end + 1 == areas.len() && end - start >= 3 {
                end -= 1;
                sum -= areas[end];
                usable += GAP;
            }
            rows.push((start..end, sum / usable));
            start = end;
        }

        let heading = if labels { HEADING } else { 0. };
        let fixed = (heading + GAP) * rows.len() as f64 - GAP;
        let maps: f64 = rows.iter().map(|(_, h)| h.max(MIN_HEIGHT)).sum();
        let stretch = ((height - fixed) / maps).max(1.);
        let mut panels = Vec::with_capacity(crates.len());
        let mut y = heading;
        for (range, h) in rows {
            let row_height = h.max(MIN_HEIGHT) * stretch;
            let divisor = if range.len() == crates.len() {
                h
            } else {
                h.max(MIN_HEIGHT)
            };
            let mut x = 0.;
            for i in range {
                let c = &mut crates[i];
                c.rect = Rect {
                    x,
                    y,
                    width: areas[i] / divisor,
                    height: row_height,
                };
                panels.push(Panel {
                    id: c.id,
                    name: c.name,
                    share: c.expressions / total,
                    rect: c.rect,
                });
                x += c.rect.width + GAP;
            }
            y += row_height + GAP + heading;
        }
        Self {
            panels,
            height: height.max(fixed + maps),
        }
    }
}
