#[path = "commands/concurrency.rs"]
mod concurrency;

use lens_core::{analysis::Workspace, model::Report, object, query::QueryEngine, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const LENS: &str = env!("CARGO_BIN_EXE_lens");
const REPORT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/workspace.lens");
const PROJECT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/workspace");

struct Temp(PathBuf);
impl Temp {
    fn new(label: &str) -> Self {
        let path = env::temp_dir().join(format!("lens-test-{}-{label}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn command(args: &[&str], status: i32) -> Value {
    command_in(Path::new("."), args, status)
}

fn command_in(cwd: &Path, args: &[&str], status: i32) -> Value {
    let result = Command::new(LENS)
        .current_dir(cwd)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert_eq!(result.status.code(), Some(status), "{args:?} {stderr}");
    let output = String::from_utf8(result.stdout).unwrap();
    let data = if status == 0 {
        Value::parse(&output).unwrap()
    } else {
        assert!(output.is_empty());
        Value::parse(stderr.lines().last().unwrap()).unwrap()
    };
    assert_eq!(data.text("schema").unwrap(), "rustc-lens.cli/1");
    if status == 0 {
        assert_eq!(data.text("command").unwrap(), args[0]);
        data
    } else {
        assert!(data["error"].text("message").is_ok());
        data["error"].clone()
    }
}
fn ok(args: &[&str]) -> Value {
    command(args, 0)
}

#[test]
fn monomorphizations_count_distinct_symbols_in_saved_reports() {
    let metric = "monomorphizations";
    let result = ok(&["explain", REPORT, "--metric", metric, "--symbol", "render"]);
    assert_eq!(result["measurement"].uint("value").unwrap(), 2);
    let versions = result.rows("results").unwrap();
    assert_eq!(versions.len(), 2);
    assert_ne!(
        versions[0]["evidence"]["symbol"],
        versions[1]["evidence"]["symbol"]
    );
    let aggregate = ok(&["aggregate", REPORT, "--metric", metric]);
    let summary = ok(&["summary", REPORT]);
    assert_eq!(
        summary.uint(metric).unwrap(),
        aggregate.rows("results").unwrap()[0].uint("value").unwrap()
    );
}

#[test]
fn locality_labels_and_keys_agree_across_commands() {
    let catalog = ok(&["metrics", "--select", "metric,label"]);
    let inspect = ok(&["inspect", REPORT, "--symbol", "locations"]);
    for (key, label, percent) in [
        ("module-locality", "Call locality (module)", 50.),
        ("file-locality", "Call locality (files)", 75.),
    ] {
        let entry = catalog
            .rows("results")
            .unwrap()
            .iter()
            .find(|row| row["metric"].as_str() == Some(key))
            .unwrap();
        assert_eq!(entry.text("label").unwrap(), label);
        let measurement = &inspect["measurements"][key];
        assert_eq!(measurement["label"], entry["label"]);
        assert_eq!(measurement["value"].as_f64(), Some(percent));
        let rank = ok(&["rank", REPORT, "--metric", key, "--limit", "1"]);
        assert_eq!(rank["label"], entry["label"]);
        assert_eq!(rank["metric"], entry["metric"]);
    }
}

#[test]
fn locality_mode_applies_to_aggregates_blends_inspect_and_explain() {
    for (mode, denominator, local_calls) in [("workspace", 24, 1), ("classified", 55, 3)] {
        let aggregate = ok(&[
            "aggregate",
            REPORT,
            "--metric",
            "module-locality",
            "--locality",
            mode,
        ]);
        let total = &aggregate.rows("results").unwrap()[0];
        assert_eq!(aggregate.text("locality").unwrap(), mode);
        assert_eq!(total.uint("denominator").unwrap(), denominator);
        assert_eq!(total.uint("numerator").unwrap(), 17);
        assert_eq!(total.uint("excluded").unwrap(), 63 - denominator);
        let inspect = ok(&["inspect", REPORT, "--symbol", "loops", "--locality", mode]);
        let explain = ok(&[
            "explain",
            REPORT,
            "--symbol",
            "loops",
            "--metric",
            "module-locality",
            "--locality",
            mode,
        ]);
        let blend = ok(&[
            "rank",
            REPORT,
            "--blend",
            "module-locality=1,file-locality=1",
            "--search",
            "loops",
            "--locality",
            mode,
        ]);
        let inputs = &blend.rows("results").unwrap()[0]["inputs"];
        let m = &explain["measurement"];
        assert_eq!(m.uint("denominator").unwrap(), local_calls);
        assert_eq!(inputs["file-locality"].uint("denominator").unwrap(), 1);
        assert_eq!(&inputs["module-locality"], m);
        assert_eq!(
            inspect["measurements"]["module-locality"]["value"],
            m["value"]
        );
    }
    command(
        &[
            "rank",
            REPORT,
            "--metric",
            "module-locality",
            "--locality",
            "bad",
        ],
        2,
    );
}

#[test]
fn locality_mode_is_reflected_in_both_visual_exports() {
    let dir = Temp::new("locality");
    let html = dir.file("viewer.html");
    ok(&["render", REPORT, "-o", &html, "--locality", "classified"]);
    let data = snapshot(Path::new(&html));
    assert_eq!(data.text("locality").unwrap(), "classified");
    let body = data
        .rows("bodies")
        .unwrap()
        .iter()
        .find(|r| r["name"].as_str() == Some("loops"))
        .unwrap();
    let modes = &body["locality"]["module-locality"];
    assert_eq!(
        body["values"]["module-locality"],
        modes["classified"]["value"]
    );
    for mode in ["workspace", "classified"] {
        let path = dir.file(&format!("{mode}.svg"));
        let mut args = vec![
            "svg",
            REPORT,
            "-m",
            "module-locality",
            "--search",
            "loops",
            "-o",
            &path,
        ];
        if mode == "classified" {
            args.extend(["--locality", mode]);
        }
        let manifest = ok(&args);
        assert_eq!(manifest.text("locality").unwrap(), mode);
        assert_eq!(
            manifest.rows("results").unwrap()[0]["maximum"],
            modes[mode]["value"]
        );
        let svg = fs::read_to_string(&path).unwrap();
        assert!(svg.contains(&format!(r#"data-locality="{mode}""#)));
        assert!(svg.contains(&format!(
            "1/{} local · {} excluded",
            modes[mode]["denominator"], modes[mode]["excluded"]
        )));
    }
}

#[test]
fn agent_can_page_then_select_and_follow_opaque_ids() {
    let summary = ok(&["summary", REPORT]);
    assert_eq!(summary.uint("crates").unwrap(), 2);
    assert_eq!(summary.uint("files").unwrap(), 3);
    assert_eq!(summary.uint("modules").unwrap(), 4);
    let filtered = ok(&["summary", REPORT, "--exclude-macro-only"]);
    assert_eq!(
        summary.uint("definitions").unwrap() - filtered.uint("definitions").unwrap(),
        1
    );
    let page = ok(&[
        "rank", REPORT, "--metric", "size", "--limit", "2", "--select", "id,name",
    ]);
    assert_eq!(page.uint("next_offset").unwrap(), 2);
    assert_eq!(page["total"], summary["definitions"]);
    let items = page.rows("results").unwrap();
    assert_eq!(items.len(), 2);
    let next = ok(&[
        "rank", REPORT, "--metric", "size", "--limit", "1", "--offset", "1", "--select", "id,name",
    ]);
    assert_eq!(next.rows("results").unwrap()[0], items[1]);
    assert_eq!(items[0].as_object().unwrap().len(), 2);
    let info = ok(&[
        "inspect",
        REPORT,
        "--id",
        items[0].text("id").unwrap(),
        "--select",
        "name,measurements.size.value",
    ]);
    assert_eq!(info["name"], items[0]["name"]);
    assert!(info.uint("measurements.size.value").unwrap() > 0);
    assert!(info.get("measurements").is_none());
    let tail = ok(&["rank", REPORT, "--metric", "size", "--offset", "1000"]);
    assert_eq!(tail["next_offset"], Value::Null);
    assert!(tail.rows("results").unwrap().is_empty());
}

#[test]
fn related_sites_and_inclusive_evidence_have_source_locations() {
    let incoming = ok(&["callers", REPORT, "--symbol", "local"]);
    let from_locations = incoming
        .rows("results")
        .unwrap()
        .iter()
        .filter(|r| r["peer"]["name"].as_str() == Some("locations"))
        .count();
    assert_eq!(from_locations, 2);
    let outgoing = ok(&["callees", REPORT, "--symbol", "dispatch"]);
    assert_eq!(outgoing.uint("total").unwrap(), 4);
    let peers = ok(&["shared-fields", REPORT, "--symbol", "main"]);
    assert_eq!(peers.uint("total").unwrap(), 3);
    let result = ok(&[
        "explain", REPORT, "--symbol", "root", "--metric", "branches", "--depth", "all",
    ]);
    assert_eq!(result["coverage"].uint("definitions").unwrap(), 4);
    let leaf = result
        .rows("results")
        .unwrap()
        .iter()
        .find(|r| r["amount"].as_u64() == Some(1))
        .unwrap();
    let path = leaf.rows("via").unwrap();
    assert_eq!(path.len(), 2);
    assert!(path.iter().all(|s| s.uint("line").unwrap() > 0));
    assert_eq!(path[1]["to"], leaf["owner"]);
    let [branch] = leaf["evidence"].rows("sites").unwrap() else {
        panic!("expected one branch site")
    };
    assert!(branch.uint("column").unwrap() > 0);
}

#[test]
fn blend_file_and_unknown_inputs_survive_paging() {
    let dir = Temp::new("blend");
    let weights = dir.file("weights.json");
    fs::write(&weights, r#"{"copy-volume":0.6,"size":0.4}"#).unwrap();
    let rank = ok(&[
        "rank",
        REPORT,
        "--blend",
        &format!("@{weights}"),
        "--normalize",
        "workspace",
        "--scale",
        "sqrt",
        "--limit",
        "1",
    ]);
    let inputs = &rank.rows("results").unwrap()[0]["inputs"];
    assert_eq!(inputs["size"]["comparison_count"], rank["total"]);
    assert_eq!(rank["availability"].uint("unavailable").unwrap(), 2);
    let aggregate = ok(&["aggregate", REPORT, "--by", "module", "--metric", "size"]);
    assert_eq!(aggregate.uint("total").unwrap(), 4);
}

#[test]
fn invalid_requests_have_machine_readable_diagnostics() {
    let err = command(&["inspect", REPORT, "--symbol", "clone"], 2);
    assert_eq!(err.text("code").unwrap(), "ambiguous_symbol");
    assert_eq!(err.rows("candidates").unwrap().len(), 2);
    for args in [
        &["rank", REPORT, "--metric", "mystery"][..],
        &["summary", REPORT, "--select", "oops"],
        &["inspect", REPORT, "--id", "absent"],
        &["rank", REPORT, "--blend", "size=nan"],
        &["rank", REPORT, "--metric", "size", "--depth", "-1"],
        &["rank", REPORT, "--metric", "size", "--limit", "0"],
        &["scan", PROJECT, "--binary", "../wrong"],
        &["scan", PROJECT, "--", "--target-dir=build"],
    ] {
        assert!(command(args, 2).text("code").is_ok());
    }
    let tmp = Temp::new("malformed");
    let file = tmp.file("bad.json");
    for bytes in [
        r#"{"format":9}"#,
        r#"{"format":2,"bodies":[{}]}"#,
        "invalid",
    ] {
        fs::write(&file, bytes).unwrap();
        assert_eq!(
            command(&["summary", &file], 3).text("code").unwrap(),
            "invalid_report"
        );
    }
    assert_eq!(
        command(&["scan", PROJECT, "-o", &file], 2)
            .text("code")
            .unwrap(),
        "invalid_output"
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "invalid");
}

#[test]
fn unsupported_report_format_stops_queries_and_exports() {
    let dir = Temp::new("unsupported");
    let file = dir.file("input.lens");
    let html = dir.file("map.html");
    let maps = dir.file("maps");
    let mut report = Value::parse(&fs::read_to_string(REPORT).unwrap()).unwrap();
    report.set("format", 1_u64);
    fs::write(&file, report.to_string()).unwrap();
    for args in [
        &["summary", &file][..],
        &["scopes", &file, "--by", "module"],
        &["render", &file, "-o", &html],
        &["svg", &file, "-o", &maps],
    ] {
        let error = command(args, 3);
        assert_eq!(error.text("code").unwrap(), "invalid_report");
        assert_eq!(
            error.text("message").unwrap(),
            "Unsupported report format 1"
        );
    }
    assert!(!Path::new(&html).exists());
    assert!(!Path::new(&maps).exists());
}

fn snapshot(path: &Path) -> Value {
    let html = fs::read_to_string(path).unwrap();
    let data = html
        .split_once(r#"<script id="facts" type="application/json">"#)
        .unwrap()
        .1;
    Value::parse(data.split_once("</script>").unwrap().0).unwrap()
}

#[test]
fn scopes_can_be_discovered_and_reused_across_commands() {
    let crates = ok(&["scopes", REPORT]);
    assert_eq!(crates.uint("total").unwrap(), 2);
    let logic = &crates.rows("results").unwrap()[1];
    assert_eq!(logic.text("name").unwrap(), "logic");
    let modules = ok(&[
        "scopes",
        REPORT,
        "--by",
        "module",
        "--crate",
        logic.text("id").unwrap(),
        "--file",
        "logic/src/lib.rs",
        "--offset",
        "1",
        "--limit",
        "1",
    ]);
    assert_eq!(modules.uint("total").unwrap(), 2);
    let inline = &modules.rows("results").unwrap()[0];
    assert_eq!(inline.text("name").unwrap(), "logic::inline");
    let rank = ok(&[
        "rank",
        REPORT,
        "--metric",
        "size",
        "--module",
        inline.text("id").unwrap(),
    ]);
    assert_eq!(rank.uint("total").unwrap(), 1);
    assert_eq!(
        rank.rows("results").unwrap()[0].text("name").unwrap(),
        "inline::nearby"
    );

    let files = ok(&[
        "scopes",
        REPORT,
        "--by",
        "file",
        "--crate=logic",
        "--module-tree",
        "logic",
    ]);
    assert_eq!(files.uint("total").unwrap(), 2);
    let file = files.rows("results").unwrap()[1].text("name").unwrap();
    let exact = ok(&["summary", REPORT, "--module", "logic"]);
    assert_eq!(
        exact.uint("definitions").unwrap() + 2,
        logic.uint("definitions").unwrap()
    );
    let either = ok(&[
        "summary",
        REPORT,
        "--crate",
        "logic",
        "--module",
        "inline",
        "--module-tree",
        "other",
        "--file",
        file,
        "--file=logic/src/lib.rs",
        "--file",
        file,
    ]);
    assert_eq!(either.uint("definitions").unwrap(), 2);
    let both = ok(&[
        "summary", REPORT, "--crate", "logic", "--crate", "app", "--file", file,
    ]);
    assert_eq!(both.uint("definitions").unwrap(), 1);
    assert_eq!(
        command(&["scopes", REPORT, "--by", "workspace"], 2)
            .text("code")
            .unwrap(),
        "invalid_request"
    );
}

#[test]
fn scoped_symbol_lookup_retains_cross_boundary_relationships() {
    let main = ok(&["inspect", REPORT, "--crate", "app", "--symbol", "main"]);
    let id = main.text("id").unwrap();
    for args in [
        &["inspect", REPORT, "--id", id, "--crate", "logic"][..],
        &[
            "explain", REPORT, "--symbol", "main", "--module", "logic", "--metric", "calls",
        ],
        &[
            "callers",
            REPORT,
            "--symbol",
            "main",
            "--file",
            "logic/src/lib.rs",
        ],
    ] {
        assert_eq!(command(args, 2).text("code").unwrap(), "not_found");
    }
    let calls = ok(&["callees", REPORT, "--id", id, "--crate", "app"]);
    assert!(calls
        .rows("results")
        .unwrap()
        .iter()
        .any(|r| r["peer"]["crate"].as_str() == Some("logic")));
    let peers = ok(&[
        "shared-fields",
        REPORT,
        "--module",
        "app",
        "--symbol",
        "main",
    ]);
    assert_eq!(peers.uint("total").unwrap(), 3);
}

#[test]
fn filtered_exports_use_selected_roots_and_full_report_locality() {
    let dir = Temp::new("filter");
    let html = dir.file("app.html");
    let svg = dir.file("app.svg");
    let args = ["--crate", "app", "--kind", "free", "--search", "MAIN"];
    let render = ok(&[
        &["render", REPORT, "--source-root", PROJECT, "-o", &html][..],
        &args,
    ]
    .concat());
    assert_eq!(render.uint("definitions").unwrap(), 1);
    assert_eq!(render.uint("embedded_files").unwrap(), 1);
    let facts = snapshot(Path::new(&html));
    assert_eq!(facts["sources"].as_object().unwrap().len(), 1);
    assert!(facts["sources"].text("app/src/main.rs").is_ok());
    let [main] = facts.rows("bodies").unwrap() else {
        panic!("expected only main")
    };
    assert!(main
        .rows("calls")
        .unwrap()
        .iter()
        .any(|c| c["linked"] == Value::Bool(true)));
    let metric = "module-locality";
    let totals = ok(&[&["aggregate", REPORT, "--metric", metric][..], &args].concat());
    let measurement = &main["locality"][metric]["workspace"];
    assert_eq!(
        measurement["denominator"],
        totals.rows("results").unwrap()[0]["denominator"]
    );
    assert!(measurement.uint("denominator").unwrap() > 0);
    let map = ok(&[&["svg", REPORT, "-m", metric, "-o", &svg][..], &args].concat());
    assert_eq!(map["definitions"], render["definitions"]);

    let previous = fs::read(&html).unwrap();
    let invalid = command(
        &[
            "render",
            REPORT,
            "--crate",
            "app",
            "--module-tree",
            "logic",
            "-o",
            &html,
        ],
        2,
    );
    assert_eq!(invalid.text("code").unwrap(), "empty_selection");
    assert_eq!(fs::read(&html).unwrap(), previous);
}

#[test]
fn rendered_data_uses_the_same_measurements_as_inspect() {
    let dir = Temp::new("render");
    let file = dir.file("report.html");
    let summary = ok(&["render", REPORT, "--source-root", PROJECT, "-o", &file]);
    assert_eq!(summary.uint("embedded_files").unwrap(), 3);
    let map = snapshot(Path::new(&file));
    assert!(map["sources"]
        .text("logic/src/lib.rs")
        .unwrap()
        .contains("pub fn buffer"));
    let ws = Workspace::new(Report::load(REPORT).unwrap()).unwrap();
    let engine = QueryEngine::new(&ws);
    for b in map.rows("bodies").unwrap() {
        let def = ws.get(b.text("id").unwrap()).unwrap();
        let data = engine.inspect(def).unwrap();
        for (key, m) in data["measurements"].as_object().unwrap() {
            assert_eq!(b["values"][key].as_f64(), m["value"].as_f64(), "{key}");
        }
    }
}

#[test]
fn embedded_sources_escape_script_tags_and_stay_under_the_root() {
    let dir = Temp::new("source");
    let root = dir.file("code");
    fs::create_dir_all(dir.file("code/logic/src")).unwrap();
    let content = r#"const TAG: &str = "</script><script>alert(1)</script>";"#;
    fs::write(dir.file("code/logic/src/lib.rs"), content).unwrap();
    #[cfg(unix)]
    {
        let outside = dir.file("outside.rs");
        fs::write(&outside, "private").unwrap();
        std::os::unix::fs::symlink(outside, dir.file("code/logic/src/other.rs")).unwrap();
    }
    let file = dir.file("out.html");
    let summary = ok(&["render", REPORT, "--source-root", &root, "-o", &file]);
    assert_eq!(summary.uint("embedded_files").unwrap(), 1);
    assert_eq!(
        snapshot(Path::new(&file))["sources"]
            .text("logic/src/lib.rs")
            .unwrap(),
        content
    );
}

#[test]
#[ignore = "requires the pinned nightly with rustc-dev and llvm-tools"]
fn fresh_multi_crate_build_matches_fixture_semantics_and_preserves_prior_output_on_failure() {
    let dir = Temp::new("scan");
    let file = dir.file("report.lens");
    let scan = ok(&[
        "scan",
        PROJECT,
        "--locked",
        "--offline",
        "--binary",
        "debug/app",
        "-o",
        &file,
    ]);
    assert_eq!(scan.uint("report_format").unwrap(), 2);
    let actual = Workspace::new(Report::load(&file).unwrap()).unwrap();
    let expected = Workspace::new(Report::load(REPORT).unwrap()).unwrap();
    let engine = QueryEngine::new(&actual);
    let reference = QueryEngine::new(&expected);
    assert_eq!(actual.report().bodies.len(), expected.report().bodies.len());
    for b in &actual.report().bodies {
        let previous = expected.resolve(None, Some(&b.name)).unwrap();
        assert_eq!(b.site, previous.site);
        assert!(!b.events.iter().any(|e| e.kind == "mir-unavailable"));
        let data = engine.inspect(b).unwrap();
        let baseline = reference.inspect(previous).unwrap();
        for (key, m) in baseline["measurements"].as_object().unwrap() {
            if !matches!(
                key.as_str(),
                "machine-code-size" | "copy-volume" | "monomorphizations"
            ) {
                assert_eq!(&data["measurements"][key], m, "{} {key}", b.name);
            }
        }
    }
    let buffer = actual.resolve(None, Some("buffer")).unwrap();
    assert_eq!(
        engine.inspect(buffer).unwrap()["measurements"]["copy-volume"]
            .uint("value")
            .unwrap(),
        4096
    );
    let render = actual.resolve(None, Some("render")).unwrap();
    assert_eq!(render.instances.len(), 2);
    assert!(render
        .instances
        .iter()
        .all(|i| i.linked_bytes.is_some_and(|n| n > 0)));
    let main = actual.resolve(None, Some("main")).unwrap();
    assert_eq!(actual.shared(main, None).unwrap().len(), 3);
    let previous = fs::read(&file).unwrap();
    let error = command(
        &[
            "scan",
            PROJECT,
            "--locked",
            "--offline",
            "--bin",
            "absent",
            "-o",
            &file,
        ],
        3,
    );
    assert_eq!(error.text("code").unwrap(), "scan_failed");
    assert_eq!(fs::read(file).unwrap(), previous);
}

#[test]
fn svg_default_exports_the_catalog_next_to_the_report() {
    let dir = Temp::new("svg-default");
    let report = dir.file("my scan.lens");
    fs::copy(REPORT, &report).unwrap();
    let run = ok(&["svg", &report]);
    assert_eq!(run.text("report").unwrap(), report);
    assert_eq!(run.text("requested_layout").unwrap(), "auto");
    assert_eq!(run.text("layout").unwrap(), "workspace");
    assert_eq!(run["scanned"], Value::Bool(false));
    assert_eq!(run.uint("report_format").unwrap(), 2);
    assert_eq!(run.text("output").unwrap(), dir.file("my scan-svg"));
    assert_eq!(run["total"], ok(&["metrics"])["total"]);
    for m in run.rows("results").unwrap() {
        let key = m.text("metric").unwrap();
        let output = dir.file(&format!("my scan-svg/{key}.svg"));
        assert_eq!(m.text("output").unwrap(), output);
        let svg = fs::read_to_string(output).unwrap();
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>\n"));
        assert!(svg.contains(&format!("data-metric=\"{key}\"")));
        assert_eq!(
            svg.matches("class=\"tile\"").count(),
            run.uint("tiles").unwrap() as usize
        );
        assert!(!svg.contains("<script") && !svg.contains("<foreignObject"));
    }
}

#[test]
fn svg_checks_workspace_and_report_options_before_building() {
    let dir = Temp::new("svg-preflight");
    let report = dir.file("new.lens");
    let map = dir.file("calls.svg");
    for args in [
        &["svg", REPORT, "--report", &report][..],
        &["svg", REPORT, "--release"],
        &["svg", "-", "--offline"],
        &["svg", REPORT, "--", "--workspace"],
        &["svg", PROJECT, "--report", "-"],
        &["svg", PROJECT, "--report", &report, "-o", &report],
        &["svg", PROJECT, "--report", &report, "-m", "unknown"],
        &["svg", PROJECT, "--report", &report, "--layout", "invalid"],
        &["svg", PROJECT, "--binary", "../bad"],
        &["svg", PROJECT, "--", "--target-dir=build"],
    ] {
        command(args, 2);
        assert!(!Path::new(&report).exists());
    }
    fs::write(&map, "keep").unwrap();
    let args = [
        "svg", PROJECT, "--report", &report, "-m", "calls", "-o", &map,
    ];
    assert_eq!(command(&args, 2).text("code").unwrap(), "output_exists");
    assert!(!Path::new(&report).exists());
    fs::write(&report, "other data").unwrap();
    let mut force = args.to_vec();
    force.push("--force");
    assert_eq!(command(&force, 2).text("code").unwrap(), "invalid_output");
    assert_eq!(fs::read_to_string(&report).unwrap(), "other data");
    assert_eq!(fs::read_to_string(&map).unwrap(), "keep");
}

#[test]
#[ignore = "requires the pinned nightly with rustc-dev and llvm-tools"]
fn svg_scans_the_current_crate_by_default_and_refreshes_its_own_maps() {
    let dir = Temp::new("svg-crate");
    fs::write(
        dir.file("Cargo.toml"),
        "[package]\nname = 'demo'\nversion = '0.1.0'\nedition = '2021'\n",
    )
    .unwrap();
    fs::create_dir(dir.file("src")).unwrap();
    let source = dir.file("src/lib.rs");
    fs::write(&source, "pub fn first() -> u32 { 1 }").unwrap();
    let initial = command_in(&dir.0, &["svg", "--offline"], 0);
    let report = dir.file("target/lens/report.lens");
    let size = dir.file("target/lens/svg/size.svg");
    let calls = dir.file("target/lens/svg/calls.svg");
    assert_eq!(initial.text("report").unwrap(), report);
    assert_eq!(initial.text("output").unwrap(), dir.file("target/lens/svg"));
    assert_eq!(initial["scanned"], Value::Bool(true));
    assert_eq!(initial["total"], ok(&["metrics"])["total"]);
    assert_eq!(initial.uint("tiles").unwrap(), 1);
    assert!(fs::read_to_string(&size).unwrap().contains("first"));
    let old_calls = fs::read(&calls).unwrap();
    fs::write(&source, "pub fn second() -> u32 { 2 }").unwrap();
    let refresh = command_in(&dir.0, &["svg", "--offline", "-m", "size"], 0);
    assert_eq!(refresh.uint("total").unwrap(), 1);
    let map = fs::read_to_string(&size).unwrap();
    assert!(map.contains("second") && !map.contains("first"));
    assert_eq!(fs::read(&calls).unwrap(), old_calls);
    assert_eq!(Report::load(&report).unwrap().bodies[0].name, "second");
    let previous = fs::read(&report).unwrap();
    fs::write(&source, "this fails to compile").unwrap();
    let err = command_in(&dir.0, &["svg", "--offline"], 3);
    assert_eq!(err.text("code").unwrap(), "scan_failed");
    assert_eq!(fs::read_to_string(&size).unwrap(), map);
    assert_eq!(fs::read(&report).unwrap(), previous);
    fs::write(&calls, "unrelated").unwrap();
    let err = command_in(&dir.0, &["svg", "--offline"], 2);
    assert_eq!(err.text("code").unwrap(), "output_exists");
    assert_eq!(fs::read_to_string(&calls).unwrap(), "unrelated");
}

#[test]
#[ignore = "requires the pinned nightly with rustc-dev and llvm-tools"]
fn svg_saves_the_full_scan_and_matches_a_filtered_export_from_disk() {
    let dir = Temp::new("svg-live");
    let report = dir.file("reports/build.lens");
    let map = dir.file("maps/copies.svg");
    let run = ok(&[
        "svg",
        PROJECT,
        "--locked",
        "--offline",
        "--binary",
        "debug/app",
        "--report",
        &report,
        "--crate",
        "logic",
        "-m",
        "copy-volume",
        "-o",
        &map,
        "--",
        "--workspace",
    ]);
    assert_eq!(run.text("report").unwrap(), report);
    assert_eq!(run.text("binary").unwrap(), "app");
    assert_eq!(run.text("output").unwrap(), map);
    let summary = ok(&["summary", &report]);
    assert_eq!(summary.uint("crates").unwrap(), 2);
    assert!(summary.uint("definitions").unwrap() > run.uint("definitions").unwrap());
    let from_disk = dir.file("from-disk.svg");
    ok(&[
        "svg",
        &report,
        "--crate",
        "logic",
        "-m",
        "copy-volume",
        "-o",
        &from_disk,
    ]);
    assert_eq!(fs::read(&map).unwrap(), fs::read(&from_disk).unwrap());

    let stream_report = dir.file("stdout.lens");
    let result = Command::new(LENS)
        .args([
            "svg",
            PROJECT,
            "--locked",
            "--offline",
            "--package",
            "logic",
            "--report",
            &stream_report,
            "-m",
            "calls",
            "-o",
            "-",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stdout.starts_with(b"<svg ") && result.stdout.ends_with(b"</svg>\n"));
    assert_eq!(ok(&["summary", &stream_report]).uint("crates").unwrap(), 1);
}

fn svg_report(bodies: impl IntoIterator<Item = Value>) -> String {
    let empty = Value::Array(vec![]);
    let defaults = object!(
        "kind"=>"free", "line"=>1_u64, "column"=>1_u64, "branches"=>0_u64,
        "macro_expressions"=>0_u64, "macros"=>Value::object(), "events"=>&empty,
        "clones"=>&empty, "instances"=>&empty, "fields"=>&empty, "calls"=>&empty
    );
    let bodies = Value::array(bodies.into_iter().map(|fields| {
        let mut body = defaults.clone();
        body.extend(fields);
        body
    }));
    object!("format"=>Report::FORMAT, "binary"=>Value::Null, "rustc"=>"test",
            "build"=>Value::object(), "bodies"=>bodies)
    .to_string()
}

#[test]
fn svg_auto_grows_for_hidden_crates_and_reports_the_actual_dimensions() {
    let dir = Temp::new("svg-grid");
    let report = dir.file("large.lens");
    let bodies = (0..100).map(|i| {
        let size = if i < 2 { 4410_u64 } else { 10 };
        let name = format!("crate_{i}");
        object!("id"=>format!("f{i}"), "name"=>"main", "file"=>format!("c{i}/src/main.rs"),
                "crate"=>&name, "crate_id"=>&name, "module"=>&name, "module_id"=>&name,
                "expressions"=>size)
    });
    fs::write(&report, svg_report(bodies)).unwrap();

    let grid = dir.file("grid.svg");
    let run = ok(&["svg", &report, "-m", "size", "-o", &grid]);
    assert_eq!(run.text("requested_layout").unwrap(), "auto");
    assert_eq!(run.text("layout").unwrap(), "crates");
    assert_eq!(run.uint("tiles").unwrap(), 100);
    assert_eq!(run.uint("width").unwrap(), 1600);
    let height = run.uint("height").unwrap();
    assert!(height > 1000);
    let svg = fs::read_to_string(&grid).unwrap();
    assert!(svg.contains(&format!(
        r#"width="1600" height="{height}" viewBox="0 0 1600.0000 {height}.0000""#
    )));
    assert!(svg.contains(r#"data-layout="crates""#));
    assert_eq!(svg.matches(r#"class="crate-heading""#).count(), 100);
    assert_eq!(svg.matches(">45% expr.</text>").count(), 2);
    for i in 0..100 {
        assert!(svg.contains(&format!(">crate_{i}</text>")));
    }

    let explicit = dir.file("explicit.svg");
    ok(&[
        "svg",
        &report,
        "--layout=crates",
        "-m",
        "size",
        "-o",
        &explicit,
    ]);
    assert_eq!(svg, fs::read_to_string(explicit).unwrap());

    let fixed = dir.file("fixed.svg");
    let run = ok(&[
        "svg",
        &report,
        "--layout",
        "workspace",
        "-m",
        "size",
        "-o",
        &fixed,
    ]);
    assert_eq!(run.text("layout").unwrap(), "workspace");
    assert_eq!(run.uint("height").unwrap(), 1000);
    let svg = fs::read_to_string(fixed).unwrap();
    assert_eq!(
        (0..100)
            .filter(|i| svg.contains(&format!(">crate_{i}</text>")))
            .count(),
        2
    );
    assert_eq!(svg.matches(r#"class="tile""#).count(), 100);

    let filtered = ok(&[
        "svg",
        &report,
        "--layout",
        "auto",
        "--crate",
        "crate_98",
        "-m",
        "size",
        "-o",
        &dir.file("one.svg"),
    ]);
    assert_eq!(filtered.text("layout").unwrap(), "workspace");
    assert_eq!(filtered.uint("tiles").unwrap(), 1);
}

#[test]
fn svg_uses_one_layout_for_a_filtered_batch_and_respects_request_order() {
    let dir = Temp::new("svg-selection");
    let path = dir.file("maps");
    let run = ok(&[
        "svg",
        REPORT,
        "--metric=size,branches",
        "-m",
        "dynamic-dispatch,size",
        "-o",
        &path,
        "--crate",
        "logic",
        "--normalize",
        "module",
        "--scale",
        "log",
        "--exclude-macro-only",
        "--theme",
        "light",
        "--labels",
        "none",
        "--size",
        "1200x700",
    ]);
    let results = run.rows("results").unwrap();
    assert_eq!(
        results
            .iter()
            .map(|r| r.text("metric").unwrap())
            .collect::<Vec<_>>(),
        ["size", "branches", "dynamic-dispatch"]
    );
    let summary = ok(&[
        "summary",
        REPORT,
        "--crate",
        "logic",
        "--exclude-macro-only",
    ]);
    assert_eq!(summary["definitions"], run["tiles"]);
    let mut geometry = None;
    for m in results {
        let svg = fs::read_to_string(m.text("output").unwrap()).unwrap();
        assert!(svg.contains("width=\"1200\" height=\"700\""));
        let rects: Vec<_> = svg
            .split("<g class=\"tile\"")
            .skip(1)
            .map(|group| {
                let rect = group.split_once("<rect ").unwrap().1;
                rect.split_once(" fill=").unwrap().0.to_owned()
            })
            .collect();
        assert_eq!(rects.len(), run.uint("tiles").unwrap() as usize);
        assert_eq!(&rects, geometry.get_or_insert_with(|| rects.clone()));
    }
}

#[test]
fn svg_stdout_is_clean_and_matches_the_file_byte_for_byte() {
    let dir = Temp::new("svg-stdout");
    let path = dir.file("single.svg");
    let args = [
        "svg",
        REPORT,
        "-m",
        "copy-volume",
        "--source-base",
        "https://example.com/tree",
        "--title",
        "Work & <code> \"Map\"",
        "--search",
        "buffer",
        "--per-100",
        "--output",
    ];
    let result = Command::new(LENS).args(args).arg("-").output().unwrap();
    assert!(result.status.success() && result.stderr.is_empty());
    let svg = String::from_utf8(result.stdout).unwrap();
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>\n"));
    assert!(svg.contains("Work &amp; &lt;code&gt; &quot;Map&quot;"));
    assert!(svg.contains("https://example.com/tree/logic/src/lib.rs#L"));
    assert!(svg.contains("bytes per 100 expr."));
    let mut to_file = args.to_vec();
    to_file.push(&path);
    ok(&to_file);
    assert_eq!(svg, fs::read_to_string(path).unwrap());

    let mut piped = args;
    piped[1] = "-";
    let pipe = Command::new(LENS)
        .args(piped)
        .arg("-")
        .stdin(fs::File::open(REPORT).unwrap())
        .output()
        .unwrap();
    assert!(pipe.status.success());
    assert_eq!(pipe.stdout, svg.as_bytes());
}

#[test]
fn svg_preflights_all_destinations_and_replaces_only_requested_files() {
    let dir = Temp::new("svg-conflicts");
    let maps = dir.file("charts");
    fs::create_dir(&maps).unwrap();
    let collisions = dir.file("charts/calls.svg");
    let untouched = dir.file("charts/other.svg");
    fs::write(&collisions, "prior").unwrap();
    fs::write(&untouched, "unrelated").unwrap();
    let mut args = vec!["svg", REPORT, "-m", "size,calls", "-o", &maps];
    let error = command(&args, 2);
    assert_eq!(error.text("code").unwrap(), "output_exists");
    assert!(!Path::new(&dir.file("charts/size.svg")).exists());
    assert_eq!(fs::read_to_string(&collisions).unwrap(), "prior");
    args.push("--force");
    ok(&args);
    assert!(fs::read_to_string(&collisions)
        .unwrap()
        .starts_with("<svg "));
    assert_eq!(fs::read_to_string(&untouched).unwrap(), "unrelated");
    assert_eq!(fs::read_dir(&maps).unwrap().count(), 3);
}

#[test]
fn svg_rejects_invalid_or_ambiguous_requests_before_writing() {
    let dir = Temp::new("svg-invalid");
    let absent = dir.file("absent");
    let one = dir.file("one.svg");
    for flags in [
        &["-m", "size,typo"][..],
        &["-m", "size,,calls"],
        &["-m", "--theme", "dark"],
        &["--all", "-m", "calls"],
        &["--size", "200x0"],
        &["--theme", "bright"],
        &["--labels", "maybe"],
        &["--layout", "maybe"],
        &["--layout", "workspace", "--layout", "crates"],
        &["--scale", "percentage"],
        &["--normalize", "method"],
        &["--source-base", "javascript:alert(1)"],
        &["--search", "zzzzzz"],
        &["-m", "max-loop-depth", "--per-100"],
    ] {
        let mut args = vec!["svg", REPORT, "-o", &absent];
        args.extend_from_slice(flags);
        command(&args, 2);
        assert!(!Path::new(&absent).exists(), "{flags:?}");
    }
    command(&["svg", REPORT, "-o", &one], 2);
    assert!(!Path::new(&one).exists());
    command(&["svg", REPORT, "-m", "size", "-o", "-"], 2);
    let raw = Command::new(LENS)
        .args(["svg", REPORT, "-o", "-"])
        .output()
        .unwrap();
    assert_eq!(raw.status.code(), Some(2));
    assert!(raw.stdout.is_empty());
}

#[test]
fn svg_escapes_untrusted_names_and_skips_links_outside_the_source_root() {
    let dir = Temp::new("svg-escaping");
    let report = dir.file("input.lens");
    let maps = dir.file("out");
    let body = object!(
        "id"=>"f\"&", "name"=>"</title><script>evil()</script>", "file"=>"../src/lib.rs",
        "crate"=>"lib", "crate_id"=>"lib", "module"=>"lib", "module_id"=>"lib",
        "expressions"=>1_u64
    );
    fs::write(&report, svg_report([body])).unwrap();
    let run = ok(&[
        "svg",
        &report,
        "-o",
        &maps,
        "--source-base",
        "https://example.com/repo",
    ]);
    assert_eq!(
        run.uint("total").unwrap(),
        lens_core::metrics::METRICS.len() as u64
    );
    for item in run.rows("results").unwrap() {
        let svg = fs::read_to_string(item.text("output").unwrap()).unwrap();
        assert!(!svg.contains("<script>") && !svg.contains("xlink:href"));
        assert!(svg.contains("&lt;/title&gt;") && svg.contains("f&quot;&amp;"));
    }
}
