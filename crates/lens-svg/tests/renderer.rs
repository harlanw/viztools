use lens_core::{
    analysis::Workspace,
    metrics::{Locality, Metric},
    model::Report,
    query::Selection,
};
use lens_svg::{has_lens_header, Labels, Layout, Options, Renderer, Theme};

const REPORT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/workspace.lens");

fn workspace() -> Workspace {
    Workspace::new(Report::load(REPORT).unwrap()).unwrap()
}

#[test]
fn grid_preserves_cross_crate_measurements_colors_and_metric_geometry() {
    let ws = workspace();
    let selection = Selection::default();
    let options = Options {
        layout: Layout::Crates,
        width: 480,
        height: 320,
        ..Default::default()
    };
    let grid = Renderer::new(&ws, &selection, &options).unwrap();
    let fixed_options = Options {
        layout: Layout::Workspace,
        ..options.clone()
    };
    let fixed = Renderer::new(&ws, &selection, &fixed_options).unwrap();
    assert_eq!(grid.layout(), Layout::Crates);
    assert_eq!(grid.width(), fixed.width());
    assert!(grid.height() > fixed.height());
    assert_eq!(grid.tile_count(), fixed.tile_count());

    let mut geometry = None;
    for key in ["size", "module-locality", "copy-volume"] {
        let metric = Metric::get(key).unwrap();
        let doc = grid.render(metric).unwrap();
        let original = fixed.render(metric).unwrap();
        assert_eq!(doc.maximum, original.maximum);
        assert_eq!(doc.unavailable, original.unavailable);
        assert_eq!(doc.partial, original.partial);
        let tiles = |svg: &str| {
            svg.split(r#"<g class="tile" "#)
                .skip(1)
                .map(|tile| {
                    let (attrs, body) = tile.split_once('>').unwrap();
                    let rect = body.split_once("<rect ").unwrap().1;
                    let (bounds, style) = rect.split_once(" fill=").unwrap();
                    let color = style.split_once(" stroke=").unwrap().0;
                    (bounds.to_owned(), format!("{attrs} {color}"))
                })
                .unzip::<_, _, Vec<_>, Vec<_>>()
        };
        let (bounds, measurements) = tiles(&doc.svg);
        assert_eq!(bounds.len(), grid.tile_count());
        assert_eq!(measurements, tiles(&original.svg).1);
        if let Some(reference) = &geometry {
            assert_eq!(&bounds, reference);
        } else {
            geometry = Some(bounds);
        }
    }
}

#[test]
fn crate_headings_respect_ids_escaping_and_label_modes() {
    let mut report = Report::load(REPORT).unwrap();
    for b in &mut report.bodies {
        b.crate_id = format!("{}\"&", b.crate_name);
        b.crate_name = "<same>".into();
    }
    let ws = Workspace::new(report).unwrap();
    for labels in [Labels::Auto, Labels::Names, Labels::None] {
        let options = Options {
            labels,
            layout: Layout::Crates,
            ..Default::default()
        };
        let grid = Renderer::new(&ws, &Selection::default(), &options).unwrap();
        let svg = grid.render(Metric::get("calls").unwrap()).unwrap().svg;
        assert!(!svg.contains("<same>"));
        assert_eq!(svg.contains("% expr.</text>"), labels == Labels::Auto);
        if labels == Labels::None {
            assert!(!svg.contains("crate-heading"));
        } else {
            assert_eq!(svg.matches(">&lt;same&gt;</text>").count(), 2);
            for id in ["app", "logic"] {
                assert!(svg.contains(&format!(r#"data-crate-id="{id}&quot;&amp;""#)));
            }
        }
    }
}

#[test]
fn renders_multiple_metrics_and_summaries_from_one_selection() {
    let ws = workspace();
    let selection = Selection {
        search: Some("locations"),
        ..Default::default()
    };
    let options = Options {
        width: 900,
        height: 500,
        title: "Tests & <examples>".into(),
        theme: Theme::Light,
        labels: Labels::Names,
        source_base: Some("https://example.com/tree/main".into()),
        locality: Locality::Classified,
        ..Default::default()
    };
    let renderer = Renderer::new(&ws, &selection, &options).unwrap();
    assert_eq!((renderer.selected(), renderer.tile_count()), (1, 1));
    let calls = renderer.render(Metric::get("calls").unwrap()).unwrap();
    assert!(has_lens_header(calls.svg.as_bytes()));
    assert!(calls.svg.contains("Tests &amp; &lt;examples&gt;"));
    assert!(calls
        .svg
        .contains("https://example.com/tree/main/logic/src/lib.rs#L"));
    assert_eq!(calls.maximum, Some(4.));
    assert_eq!((calls.partial, calls.unavailable), (0, 0));
    let locality = renderer
        .render(Metric::get("module-locality").unwrap())
        .unwrap();
    assert_eq!(locality.maximum, Some(50.));
    assert!(locality.svg.contains(r#"data-locality="classified""#));
    assert_eq!(
        calls.svg,
        renderer.render(Metric::get("calls").unwrap()).unwrap().svg
    );
}

#[test]
fn library_callers_cannot_skip_canvas_or_link_validation() {
    let ws = workspace();
    for options in [
        Options {
            width: 0,
            ..Default::default()
        },
        Options {
            height: 199,
            ..Default::default()
        },
        Options {
            source_base: Some("javascript:alert(1)".into()),
            ..Default::default()
        },
    ] {
        assert!(Renderer::new(&ws, &Selection::default(), &options).is_err());
    }
    assert!(!has_lens_header(b"<svg>unrelated</svg>"));
}
