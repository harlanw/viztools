use lens_core::{
    analysis::Workspace,
    layout::Treemap,
    metrics::Metric,
    model::Report,
    query::{Query, QueryEngine, Scale, Scope, Selection},
};
use std::collections::HashSet;

fn workspace() -> Workspace {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/workspace.lens");
    Workspace::new(Report::load(path).unwrap()).unwrap()
}

#[test]
fn tiles_cover_the_viewport_once_in_proportion_to_expression_count() {
    let ws = workspace();
    for (width, height) in [(1544., 850.), (440., 1190.), (750., 750.)] {
        let map = Treemap::fit(&ws, &Selection::default(), width, height).unwrap();
        let expressions = ws
            .report()
            .bodies
            .iter()
            .map(|b| b.expressions)
            .sum::<u64>();
        let mut ids = HashSet::new();
        assert_eq!(map.regions.iter().filter(|r| r.level == 0).count(), 2);
        assert_eq!(map.tiles.len(), ws.report().bodies.len());
        for (i, tile) in map.tiles.iter().enumerate() {
            assert!(ids.insert(&tile.body.id));
            let r = tile.rect;
            assert!(r.x >= 0. && r.y >= 0. && r.width > 0. && r.height > 0.);
            assert!(r.x + r.width <= width + 1e-8 && r.y + r.height <= height + 1e-8);
            let fraction = r.width * r.height / (width * height);
            assert!((fraction - tile.body.expressions as f64 / expressions as f64).abs() < 1e-10);
            for other in &map.tiles[..i] {
                let s = other.rect;
                assert!(
                    r.x + r.width <= s.x + 1e-8
                        || s.x + s.width <= r.x + 1e-8
                        || r.y + r.height <= s.y + 1e-8
                        || s.y + s.height <= r.y + 1e-8
                );
            }
        }
    }
}

#[test]
fn color_scores_match_rank_in_every_scope_including_ties_and_unknowns() {
    let ws = workspace();
    let selection = Selection {
        exclude_macro_only: true,
        ..Default::default()
    };
    let engine = QueryEngine::new(&ws);
    let map = Treemap::fit(&ws, &selection, 900., 600.).unwrap();
    let metric = Metric::get("copy-volume").unwrap();
    for scope in [Scope::Workspace, Scope::Crate, Scope::Module, Scope::File] {
        for scale in [Scale::Linear, Scale::Sqrt, Scale::Percentile, Scale::Log] {
            let mut query = Query::new(metric.key).unwrap();
            query.normalize = Some(scope);
            query.scale = scale;
            let ranking = engine.rank(&selection, &query).unwrap();
            let series = map.series(metric, scope, scale, false).unwrap();
            assert_eq!(series.samples.len(), ranking.results.len());
            assert!(series.unavailable > 0 && series.partial > 0);
            for (t, s) in map.tiles.iter().zip(&series.samples) {
                let r = ranking
                    .results
                    .iter()
                    .find(|r| r["id"].as_str() == Some(&t.body.id))
                    .unwrap();
                assert_eq!(s.value, r["value"].as_f64());
                assert_eq!(s.score, r["normalized"].as_f64());
                assert_eq!(s.measurement.status.label(), r["status"].as_str().unwrap());
            }
        }
    }
}

#[test]
fn rates_are_applied_only_to_eligible_metrics() {
    let ws = workspace();
    let selection = Selection {
        search: Some("locations"),
        ..Default::default()
    };
    let map = Treemap::fit(&ws, &selection, 800., 400.).unwrap();
    assert_eq!(map.tiles.len(), 1);
    assert_eq!(map.tiles[0].rect.width, 800.);
    let series = |key| {
        map.series(Metric::get(key).unwrap(), Scope::File, Scale::Linear, true)
            .unwrap()
    };
    assert_eq!(
        series("calls").maximum,
        Some(400. / map.tiles[0].body.expressions as f64)
    );
    assert_eq!(series("module-locality").maximum, Some(50.));
    for key in ["branches", "size", "max-loop-depth", "file-locality"] {
        assert!(!series(key).per_100);
    }
}
