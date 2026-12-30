use lens_core::{
    analysis::{Depth, Workspace},
    metrics::{Locality, Measurement, Metric, MetricEngine, Status, METRICS},
    model::{Definition, Event, Instance, Report},
    query::{Blend, Query, QueryEngine, Scale, Scope, Selection},
    Value,
};
use std::collections::{BTreeMap, BTreeSet};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/workspace.lens");

fn workspace() -> Workspace {
    Workspace::new(Report::load(FIXTURE).unwrap()).unwrap()
}
fn body<'a>(ws: &'a Workspace, name: &str) -> &'a Definition {
    ws.resolve(None, Some(name)).unwrap()
}
fn measure(ws: &Workspace, name: &str, key: &str, depth: Depth) -> Measurement {
    MetricEngine::new(ws)
        .measure(
            &ws.population(&[body(ws, name)], depth),
            Metric::get(key).unwrap(),
        )
        .unwrap()
}
fn check(ws: &Workspace, name: &str, key: &str, value: f64) {
    assert_eq!(
        measure(ws, name, key, Depth::Direct).value,
        Some(value),
        "{name} {key}"
    );
}

#[test]
fn branch_counts_and_nesting_follow_the_enclosing_control_flow() {
    let ws = workspace();
    check(&ws, "flow", "branches", 3.);
    check(&ws, "branch_sibling", "branches", 2.);
    check(&ws, "flow", "max-branch-depth", 2.);
    check(&ws, "branch_sibling", "max-branch-depth", 1.);
    check(&ws, "loops", "max-loop-depth", 2.);
    check(&ws, "single_while", "max-loop-depth", 1.);
    check(&ws, "waiting", "max-loop-depth", 0.);
}

#[test]
fn locality_and_dispatch_use_classified_call_sites_including_repeats() {
    let ws = workspace();
    check(&ws, "locations", "calls", 4.);
    check(&ws, "locations", "module-locality", 50.);
    check(&ws, "locations", "file-locality", 75.);
    let sites = ws.callers(&body(&ws, "local").id);
    assert_eq!(sites.filter(|(b, _)| b.name == "locations").count(), 2);
    assert_eq!(
        measure(&ws, "local", "module-locality", Depth::Direct).value,
        None
    );
    check(&ws, "dispatch", "dynamic-dispatch", 50.);
    let dispatch: Vec<_> = body(&ws, "dispatch")
        .calls
        .iter()
        .map(|c| c.dispatch.label())
        .collect();
    assert_eq!(dispatch, ["direct", "direct", "virtual", "pointer"]);
    check(&ws, "calls_dyn", "dynamic-dispatch", 100.);
    check(&ws, "locations", "dynamic-dispatch", 0.);
    check(&ws, "inside", "dynamic-dispatch", 0.);
    for name in ["generic", "local"] {
        assert_eq!(
            measure(&ws, name, "dynamic-dispatch", Depth::Direct).value,
            None
        );
    }
    let evidence = QueryEngine::new(&ws)
        .explain(
            body(&ws, "dispatch"),
            Metric::get("dynamic-dispatch").unwrap(),
            Depth::Direct,
        )
        .unwrap();
    let amounts: Vec<_> = evidence
        .results
        .iter()
        .map(|r| r.uint("amount").unwrap())
        .collect();
    assert_eq!(amounts, [0, 0, 1, 1]);
    let locality = measure(&ws, "dispatch", "module-locality", Depth::Direct);
    assert_eq!(
        (locality.known, locality.total, locality.status),
        (2, 4, Status::Partial)
    );
}

#[test]
fn workspace_locality_counts_the_same_sites_for_each_caller() {
    let ws = workspace();
    let engine = QueryEngine::new(&ws);
    for caller in &ws.report().bodies {
        let linked: Vec<_> = caller
            .calls
            .iter()
            .map(|call| ws.target(call).is_some())
            .collect();
        for key in ["module-locality", "file-locality"] {
            let explanation = engine
                .explain(caller, Metric::get(key).unwrap(), Depth::Direct)
                .unwrap();
            let counted: Vec<_> = explanation
                .results
                .iter()
                .map(|row| row["amount"] != Value::Null)
                .collect();
            assert_eq!(counted, linked, "{} {key}", caller.name);
        }
    }
    let app = Selection {
        crates: vec!["app"],
        ..Default::default()
    };
    for key in ["module-locality", "file-locality"] {
        let mut q = Query::new(key).unwrap();
        q.by = Some(Scope::Workspace);
        let row = &engine.rank(&app, &q).unwrap().results[0];
        assert_eq!(row.uint("numerator").unwrap(), 0);
        assert_eq!(row.uint("denominator").unwrap(), 5);
        assert_eq!(row.uint("excluded").unwrap(), 5);
        assert_eq!(row["value"].as_f64(), Some(0.));
    }
}

#[test]
fn classified_locality_uses_cross_crate_evidence_only_for_modules() {
    let ws = workspace();
    let engine = QueryEngine::new(&ws).with_locality(Locality::Classified);
    let inspect = engine.inspect(body(&ws, "loops")).unwrap();
    let measurements = &inspect["measurements"];
    assert_eq!(
        measurements["module-locality"].uint("denominator").unwrap(),
        3
    );
    assert_eq!(
        measurements["file-locality"].uint("denominator").unwrap(),
        1
    );
    assert_eq!(
        measurements["module-locality"].uint("numerator").unwrap(),
        1
    );
    let dispatch = engine.inspect(body(&ws, "dispatch")).unwrap();
    assert_eq!(
        dispatch["measurements"]["module-locality"]
            .uint("excluded")
            .unwrap(),
        2
    );
    let external = measure(&ws, "globals", "module-locality", Depth::Direct);
    assert_eq!(external.ratio, Some((0, 0)));
    assert_eq!(
        (external.value, external.status),
        (None, Status::Unavailable)
    );
    let broader = engine.inspect(body(&ws, "globals")).unwrap();
    assert_eq!(
        broader["measurements"]["module-locality"]["value"].as_f64(),
        Some(0.)
    );
    assert_eq!(
        broader["measurements"]["file-locality"]["value"],
        Value::Null
    );
}

#[test]
fn volume_distinguishes_no_copy_unknown_layout_and_known_subtotal() {
    let ws = workspace();
    check(&ws, "buffer", "copy-volume", 4096.);
    check(&ws, "local", "copy-volume", 0.);
    check(&ws, "globals", "copy-volume", 24.);
    assert_eq!(
        measure(&ws, "duplicate", "copy-volume", Depth::Direct).value,
        None
    );
    let partial = measure(&ws, "helper", "copy-volume", Depth::Direct);
    assert_eq!((partial.value, partial.status), (Some(8.), Status::Partial));
    for (name, bytes) in [("raw", Some(16)), ("bulk", None)] {
        assert!(body(&ws, name)
            .events
            .iter()
            .any(|e| e.kind == "bulk-copy" && e.bytes == bytes));
    }
}

#[test]
fn missing_mir_contributes_unknown_evidence_only_to_dependent_metrics() {
    let mut report = Report::load(FIXTURE).unwrap();
    let missing = report
        .bodies
        .iter_mut()
        .find(|b| b.name == "local")
        .unwrap();
    missing.events.push(Event {
        site: missing.site.clone(),
        kind: "mir-unavailable".into(),
        detail: "missing MIR".into(),
        depth: None,
        bytes: None,
        subject: None,
    });
    let ws = Workspace::new(report).unwrap();
    let engine = MetricEngine::new(&ws);
    let pop = ws.population(
        &[body(&ws, "buffer"), body(&ws, "memory"), body(&ws, "local")],
        Depth::Direct,
    );

    for (key, subtotal) in [
        ("copies", 1.),
        ("copy-volume", 4096.),
        ("possible-frees", 1.),
    ] {
        let (m, rows) = engine.explain(&pop, Metric::get(key).unwrap()).unwrap();
        assert_eq!(
            (m.value, m.status),
            (Some(subtotal), Status::Partial),
            "{key}"
        );
        assert_eq!((m.known, m.total, rows.len()), (1, 2, 2));
        assert_eq!(rows[1]["amount"], Value::Null);
        assert_eq!(rows[1]["evidence"].text("kind").unwrap(), "mir-unavailable");
    }
    let (heap, rows) = engine
        .explain(&pop, Metric::get("heap-allocations").unwrap())
        .unwrap();
    assert_eq!(
        (heap.value, heap.status, rows.len()),
        (Some(1.), Status::Estimate, 1)
    );
}

#[test]
fn distinct_fields_and_symbols_keep_the_first_owners_evidence() {
    let mut report = Report::load(FIXTURE).unwrap();
    let render = report.bodies.iter().find(|b| b.name == "render").unwrap();
    let first = &render.instances[0];
    let duplicate = Instance {
        instance: first.instance.clone(),
        symbol: first.symbol.clone(),
        linked_bytes: first.linked_bytes,
    };
    let main = report.bodies.iter_mut().find(|b| b.name == "main").unwrap();
    main.instances.push(duplicate);

    let ws = Workspace::new(report).unwrap();
    let engine = MetricEngine::new(&ws);
    let render = body(&ws, "render");
    let main = body(&ws, "main");
    let pop = ws.population(&[render, main, body(&ws, "read")], Depth::Direct);
    let (fields, rows) = engine
        .explain(&pop, Metric::get("fields").unwrap())
        .unwrap();
    assert_eq!(fields.value, Some(2.));
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.text("owner").unwrap() == main.id));

    let bytes = pop
        .bodies
        .iter()
        .flat_map(|b| &b.instances)
        .map(|i| (i.symbol.as_str(), i.linked_bytes.unwrap()))
        .collect::<BTreeMap<_, _>>();
    for (key, expected) in [
        ("monomorphizations", bytes.len() as u64),
        ("machine-code-size", bytes.values().sum()),
    ] {
        let (m, rows) = engine.explain(&pop, Metric::get(key).unwrap()).unwrap();
        assert_eq!(m.scalar(), Value::UInt(expected));
        assert_eq!(rows.len(), bytes.len());
        assert_eq!(rows[0].text("owner").unwrap(), render.id);
        assert_eq!(
            rows[0]["evidence"].text("symbol").unwrap(),
            render.instances[0].symbol
        );
    }
}

#[test]
fn global_access_modes_and_effects_stay_separate() {
    let ws = workspace();
    for (name, reads, writes) in [
        ("globals", 3., 3.),
        ("read_only", 1., 0.),
        ("write_only", 0., 1.),
    ] {
        check(&ws, name, "global-reads", reads);
        check(&ws, name, "global-writes", writes);
    }
    for (name, key, expected) in [
        ("allocator", "heap-allocations", 1.),
        ("allocator", "possible-frees", 0.),
        ("memory", "heap-allocations", 1.),
        ("memory", "possible-frees", 1.),
        ("vecs", "possible-allocations", 2.),
        ("alloc", "heap-allocations", 0.),
        ("system", "syscalls", 1.),
        ("getpid_like", "syscalls", 0.),
        ("tasks", "async-threading", 2.),
        ("waiting", "async-threading", 3.),
    ] {
        check(&ws, name, key, expected);
    }
}

#[test]
fn clone_proofs_macro_provenance_and_field_identity() {
    let ws = workspace();
    check(&ws, "read", "clone-sites", 1.);
    check(&ws, "number", "clone-on-copy", 1.);
    check(&ws, "fake", "clone-sites", 0.);
    let render = body(&ws, "render");
    assert_eq!(render.macros.len(), 1);
    assert!(render.macros.contains_key("outer"));
    let read = body(&ws, "read");
    let key = &read.fields[0].id;
    assert_ne!(key, &body(&ws, "number").fields[0].id);
    assert_ne!(
        body(&ws, "first").fields[0].id,
        body(&ws, "second").fields[0].id
    );
    assert!(ws.shared(body(&ws, "first"), None).unwrap().is_empty());
    let main = body(&ws, "main");
    let matches = ws.shared(main, Some(key)).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].peer.id, read.id);
    assert_eq!(ws.shared(main, None).unwrap().len(), 3);
    assert!(main
        .calls
        .iter()
        .any(|c| ws.target(c).is_some_and(|b| b.id == read.id)));
}

#[test]
fn breadth_first_traversal_counts_sites_but_visits_each_definition_once() {
    let ws = workspace();
    let root = body(&ws, "root");
    assert_eq!(
        measure(&ws, "root", "branches", Depth::Hops(1)).value,
        Some(0.)
    );
    assert_eq!(
        measure(&ws, "root", "branches", Depth::Hops(2)).value,
        Some(1.)
    );
    let pop = ws.population(&[root, root], Depth::All);
    assert_eq!(
        (pop.roots, pop.bodies.len(), pop.followed, pop.boundary),
        (1, 4, 6, 0)
    );
    let leaf = body(&ws, "leaf");
    let path = pop.path(&leaf.id);
    assert_eq!(path.len(), 2);
    assert_eq!(path[0].text("from").unwrap(), root.id);
    assert_eq!(path[1].text("to").unwrap(), leaf.id);
    let union = ws.population(&[root, body(&ws, "left")], Depth::Hops(1));
    assert_eq!(union.bodies.len(), 4);
    assert_eq!(
        measure(&ws, "system_via", "syscalls", Depth::Hops(1)).value,
        Some(1.)
    );
    assert_eq!(
        measure(&ws, "system_via", "syscalls", Depth::All).status,
        Status::Partial
    );
    let engine = QueryEngine::new(&ws);
    assert!(engine
        .explain(root, Metric::get("max-loop-depth").unwrap(), Depth::All)
        .is_err());
}

#[test]
fn groups_reduce_the_underlying_counts_and_depths() {
    let ws = workspace();
    let engine = QueryEngine::new(&ws);
    let rows = &ws.report().bodies;
    let mut q = Query::new("branches").unwrap();
    q.by = Some(Scope::Workspace);
    let groups = engine.rank(&Selection::default(), &q).unwrap().results;
    let branches = rows.iter().map(|b| b.branches).sum::<u64>();
    assert_eq!(groups[0].uint("value").unwrap(), branches);
    assert!(groups[0].get("denominator").is_none());
    let mut q = Query::new("dynamic-dispatch").unwrap();
    q.by = Some(Scope::Workspace);
    let groups = engine.rank(&Selection::default(), &q).unwrap().results;
    assert_eq!(groups[0].uint("numerator").unwrap(), 3);
    assert_eq!(groups[0].uint("denominator").unwrap(), 61);
    assert_eq!(groups[0].uint("total").unwrap(), 63);
    assert_eq!(groups[0].text("status").unwrap(), "partial");
    assert_eq!(groups[0]["value"].as_f64(), Some(300. / 61.));
    let mut q = Query::new("max-loop-depth").unwrap();
    q.by = Some(Scope::Module);
    let groups = engine.rank(&Selection::default(), &q).unwrap().results;
    assert_eq!(groups[0].uint("value").unwrap(), 2);
    assert_eq!(
        groups
            .iter()
            .map(|g| g.text("name").unwrap())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["app", "logic", "logic::inline", "logic::other"])
    );
}

#[test]
fn comparisons_use_filtered_scope_before_applying_signed_weights() {
    let ws = workspace();
    let engine = QueryEngine::new(&ws);
    let mut size = Query::new("size").unwrap();
    size.normalize = Some(Scope::Module);
    for scale in [Scale::Linear, Scale::Sqrt, Scale::Log, Scale::Percentile] {
        size.scale = scale;
        let rows = engine.rank(&Selection::default(), &size).unwrap().results;
        let mut maxima = BTreeMap::new();
        for r in &rows {
            let best = maxima.entry(r.text("module").unwrap()).or_insert(0_f64);
            *best = best.max(r["normalized"].as_f64().unwrap());
        }
        assert_eq!(maxima.len(), 4);
        assert!(maxima.values().all(|&v| v == 1.));
    }
    let q = Query::blend(
        Blend::new(BTreeMap::from([
            ("size".into(), 2.),
            ("branches".into(), -1.),
        ]))
        .unwrap(),
    );
    for r in engine.rank(&Selection::default(), &q).unwrap().results {
        let b = ws.get(r.text("id").unwrap()).unwrap();
        assert_eq!(
            r["value"].as_f64(),
            Some(2. * b.expressions as f64 - b.branches as f64)
        );
    }
    let mut q = Query::new("global-writes").unwrap();
    q.normalize = Some(Scope::File);
    let app = Selection {
        crates: vec!["app"],
        ..Default::default()
    };
    let row = &engine.rank(&app, &q).unwrap().results[0];
    assert_eq!(row["normalized"].as_f64(), Some(0.));
}

#[test]
fn every_rank_matches_the_explanation_and_inspector() {
    let ws = workspace();
    let engine = QueryEngine::new(&ws);
    let rows: BTreeMap<_, _> = ws
        .report()
        .bodies
        .iter()
        .map(|b| (b.id.as_str(), engine.inspect(b).unwrap()))
        .collect();
    for metric in METRICS {
        let q = Query::new(metric.key).unwrap();
        let results = engine.rank(&Selection::default(), &q).unwrap().results;
        assert_eq!(results.len(), rows.len());
        for r in &results {
            let id = r.text("id").unwrap();
            let data = engine
                .explain(ws.get(id).unwrap(), metric, Depth::Direct)
                .unwrap();
            for name in ["value", "status", "known", "total"] {
                assert_eq!(r[name], data.metadata["measurement"][name]);
                assert_eq!(r[name], rows[id]["measurements"][metric.key][name]);
            }
        }
    }
}

#[test]
fn missing_symbols_and_absent_binary_are_distinct() {
    let mut report = Report::load(FIXTURE).unwrap();
    let render = report
        .bodies
        .iter_mut()
        .find(|b| b.name == "render")
        .unwrap();
    assert_eq!(render.instances.len(), 2);
    let bytes = render.instances[1].linked_bytes.unwrap();
    render.instances[0].linked_bytes = None;
    let ws = Workspace::new(report).unwrap();
    let linked = measure(&ws, "render", "machine-code-size", Depth::Direct);
    assert_eq!(
        (linked.status, linked.value),
        (Status::Partial, Some(bytes as f64))
    );
    let mut report = Report::load(FIXTURE).unwrap();
    report.binary = None;
    let ws = Workspace::new(report).unwrap();
    assert_eq!(
        measure(&ws, "render", "machine-code-size", Depth::Direct).value,
        None
    );
}

#[test]
fn decoder_accepts_only_the_report_format_written_by_the_scanner() {
    let mut input = Value::parse(&std::fs::read_to_string(FIXTURE).unwrap()).unwrap();
    assert_eq!(input.uint("format").unwrap(), Report::FORMAT);
    Report::decode(&input).unwrap();
    for format in [0_u64, 1, 3, u64::MAX] {
        input.set("format", format);
        let error = Report::decode(&input).err().unwrap();
        assert_eq!(error.code, "invalid_report");
        assert_eq!(error.message, format!("Unsupported report format {format}"));
    }
}

#[test]
fn inconsistent_or_overflowing_reports_fail_cleanly() {
    let mut report = Report::load(FIXTURE).unwrap();
    report.bodies[1].id = report.bodies[0].id.clone();
    assert!(Workspace::new(report).is_err());
    let mut report = Report::load(FIXTURE).unwrap();
    report.bodies[0].expressions = u64::MAX;
    let ws = Workspace::new(report).unwrap();
    let engine = QueryEngine::new(&ws);
    assert!(engine.summary(&Selection::default()).is_err());
    let mut q = Query::new("size").unwrap();
    q.by = Some(Scope::Workspace);
    assert!(engine.rank(&Selection::default(), &q).is_err());
}

#[test]
fn selection_respects_module_segments_and_distinct_crate_ids() {
    let mut report = Report::load(FIXTURE).unwrap();
    report.bodies.truncate(6);
    for (i, (body, path)) in report
        .bodies
        .iter_mut()
        .zip([
            "my_lib::metrics",
            "my_lib::metrics::calls",
            "my_lib::metrics_old",
            "my_lib::metrics",
            "my_lib::nested::metrics",
            "my_lib::my_lib::metrics",
        ])
        .enumerate()
    {
        body.name = "measure".into();
        body.crate_name = "my_lib".into();
        body.crate_id = if i == 3 { "second" } else { "first" }.into();
        body.module = path.into();
        body.module_id = format!("module-{i}");
    }
    let ws = Workspace::new(report).unwrap();
    let engine = QueryEngine::new(&ws);
    let mut filter = Selection {
        crates: vec!["my-lib"],
        module_trees: vec!["metrics"],
        ..Default::default()
    };
    assert_eq!(engine.select(&filter).len(), 3);
    filter.crates = vec!["first"];
    assert_eq!(engine.select(&filter).len(), 2);
    let error = engine.resolve(&filter, None, Some("measure")).unwrap_err();
    assert_eq!(error.details.uint("total").unwrap(), 2);
    filter.crates = vec!["second"];
    assert_eq!(
        engine
            .resolve(&filter, None, Some("measure"))
            .unwrap()
            .crate_id,
        "second"
    );
    filter.crates = vec!["first"];
    filter.module_trees = vec!["my_lib::metrics"];
    assert_eq!(engine.select(&filter).len(), 2);
    filter.crates.clear();
    filter.module_trees = vec!["metrics"];
    assert!(engine.select(&filter).is_empty());
    filter.module_trees = vec!["my_lib::metrics"];
    assert_eq!(engine.select(&filter).len(), 3);
}
