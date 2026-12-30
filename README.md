# Rustc Lens

Treemaps for Rust workspaces.

![Call sites per function across lens_core, lens, lens_svg and lens_compiler](viewer/examples/calls.svg)

Each rectangle is a function in this repository, sized by expression count within its crate and colored by the number of call sites. [Interactive version with source code](viewer/examples/lens.html)

## Build

The scanner uses private `rustc` APIs from `nightly-2025-03-01`. The dev container includes this toolchain.

```sh
rustup toolchain install nightly-2025-03-01 --profile minimal --component rustc-dev --component llvm-tools
cargo +nightly-2025-03-01 build --workspace --locked --offline
export PATH="$PWD/target/debug:$PATH"
```

If you already have a report, build just the CLI with `cargo build --locked --offline` (Rust 1.86 or later).

## Scan a workspace

To reproduce the treemap above, run these commands from the repository root.

```sh
lens scan . --locked --offline --binary debug/lens -o target/self.lens
lens svg target/self.lens -m calls --layout crates --size 1240x740 \
  --title harlanw/viztools --force -o viewer/examples/calls.svg
lens render target/self.lens --source-root . -o viewer/examples/lens.html
```

`lens scan [WORKSPACE]` defaults to the current directory and writes `report.lens`. Use `-o PATH` to choose a file or `-o -` for stdout.

Only scan projects you trust. Cargo can run build scripts and procedural macros.

| Build option | Effect |
| --- | --- |
| `--package NAME`, `--bin NAME` | Select a Cargo package or binary target. |
| `--binary PATH` | Measure machine code size with `nm`. Give the path to an unstripped executable relative to the temporary target directory. |
| `--release`, `--locked`, `--offline` | Pass these flags to Cargo. |
| `--features LIST`, `--all-features`, `--no-default-features` | Select Cargo features. |
| `-- CARGO_ARGS...` | Pass arguments to `cargo build`. Include `--workspace` explicitly if needed. |

## Query a report

```sh
lens rank target/self.lens --metric calls --limit 5 --select name,value,file,line
lens explain target/self.lens --symbol output::display --metric calls \
  --select evidence.file,evidence.line,evidence.name

lens scopes target/self.lens --by module --crate lens-core
lens aggregate target/self.lens --by module --metric machine-code-size --crate lens-core
lens rank target/self.lens --module-tree lens_core::metrics --metric branches --limit 5
```

`lens metrics` lists available metrics. See `lens COMMAND --help` for options.

| Command | Result |
| --- | --- |
| `summary` | Build metadata, definition counts and call coverage. |
| `scopes --by crate\|module\|file` | Names, IDs and direct definition counts. Defaults to crates. |
| `rank --metric KEY` | Functions ordered by value, highest first. Use `--order asc` to reverse. |
| `aggregate --metric KEY --by SCOPE` | One value per workspace, crate, module or file. Defaults to the workspace. |
| `inspect` | All measurements for one function. |
| `explain --metric KEY` | Contributions to a measurement and their source locations. |
| `callers`, `callees` | Incoming or outgoing call sites. Outgoing sites include unresolved targets. |
| `shared-fields` | Functions that access the same fields. Narrow the search with `--field ID` or a field path. |

For a single function, pass `--symbol NAME` or `--id ID` to `inspect`, `explain`, `callers`, `callees` or `shared-fields`. A unique name suffix works. IDs are local to the report.

### Filters

| Option | Match |
| --- | --- |
| `--crate NAME` | Crate name or ID. `lens-core` also matches `lens_core`. |
| `--module PATH` | Definitions directly in the named module. Accepts a path or ID. |
| `--module-tree PATH` | The module and all its descendants, including inline modules. |
| `--file PATH` | Exact path recorded in the report. |

Use a full path like `--module-tree lens_core::metrics` or a path relative to the selected crate like `--crate lens-core --module-tree metrics`.

Repeat a flag to match any listed value. `--module` and `--module-tree` combine as alternatives. Crate, module and file filters must all match. Filters select the starting functions. Calls and shared fields can lead outside the selection.

`summary`, `scopes`, `rank`, `aggregate`, `render` and `svg` also accept `--kind free|method|assoc`, `--search TEXT` for a case-insensitive name search and `--exclude-macro-only`. On `shared-fields`, `--exclude-macro-only` filters the matching functions.

### Measurements

- `--depth N` follows calls up to N steps from the selected functions. The default is 0. `--depth all` counts each reachable definition once per group.
- For a weighted sum, use `--blend size=0.6,branches=0.4` or `--blend @weights.json` in place of `--metric` on `rank` or `aggregate`.
- `--normalize workspace|crate|module|file` compares functions within each filtered group. Use `--normalize workspace` to compare group totals. Choose a scale with `--scale linear|sqrt|log|percentile`.
- `--locality workspace` counts calls linked to definitions anywhere in the report. For module locality, `--locality classified` also counts calls to known external crates as nonlocal. File locality requires a linked target.

Check `status` when comparing results. A `partial` sum includes only known contributions. An `unavailable` value is `null`, including ratios with a zero denominator. Other results are marked `exact` or `estimate`.

### Async and threading

`async-threading` estimates where code creates futures, waits, spawns work or synchronizes. To locate the mutex lock in the compiler adapter, run `lens explain target/self.lens --symbol mir::install --metric async-threading`.

| Event | What counts |
| --- | --- |
| `async`, `await` | Async functions, blocks and closures, and await points. |
| `future-call` | Calls whose result `rustc` can prove implements `Future`, even if the caller drops the future. |
| `task` | Spawning or cancelling tasks, running an executor, joining or selecting futures. |
| `thread` | Thread operations, scoped work and selected Rayon operations. |
| `synchronize` | Selected lock, semaphore, notification, channel, cancellation and atomic operations. |

Lens identifies [known APIs](crates/lens-compiler/src/concurrency/library.rs) by their definitions, so import aliases work. A specific operation takes precedence over `future-call`. For example, `mutex.lock().await` on a Tokio mutex counts as one synchronization and one await. Lens counts each recognized `join!`, `try_join!` or `select!` once and examines its arguments separately.

## Treemaps

Tile area shows expression count. Color shows the selected metric. Hatching marks unavailable values and an asterisk marks partial results. Both exports accept `--source-base URL` for links to source lines.

```sh
lens render target/self.lens --crate lens-core --module-tree metrics -o target/metrics.html
lens svg target/self.lens -m calls,module-locality --crate lens-core -o target/maps
```

### Interactive HTML

`render` writes a standalone page. Choose **+ submodules** to include descendants, **Compare within** to set the color scale by group, or **Shared fields** to highlight related functions. `--source-root DIR` embeds whole Rust files, including code outside the selection.

### Static SVG

`lens svg REPORT` writes one SVG per metric to `<report-stem>-svg/` beside the report. Use `lens svg -` to read from stdin.

`lens svg [WORKSPACE]` builds the project, saves `target/lens/report.lens` and writes maps to `target/lens/svg/`. Use `--report PATH` to change the report destination. Map filters leave the full report intact.

| Layout | When to use it |
| --- | --- |
| `auto` (default) | Switch to a grid if a crate label would disappear in the workspace map. |
| `workspace` | Compare function areas across crates or require exact output dimensions. |
| `crates` | Give small crates more room. Compare function areas within a crate and use the headings to compare each crate’s share of expressions. |

Each batch uses the same tile positions for every metric. Colors use a workspace-wide scale by default. Use `--normalize crate` to color each crate independently.

| SVG option | Effect |
| --- | --- |
| `-m KEY`, `--metric KEY` | Repeat the flag or separate keys with commas. |
| `-o DIR`, `--output DIR` | Choose a directory. A single metric also accepts a file path or `-` for stdout. |
| `-f`, `--force` | Replace existing maps. Workspace scans refresh Lens maps in the default directory automatically. |
| `--normalize`, `--scale` | Set comparison group and color scale. Defaults are `workspace` and `sqrt`. |
| `--per-100` | Show eligible values per 100 expressions. |
| `--layout auto\|workspace\|crates` | Choose a layout. |
| `--size WIDTHxHEIGHT` | Defaults to `1600x1000`. The grid can grow taller to fit more rows. |
| `--theme dark\|light`, `--labels auto\|names\|none`, `--title TEXT` | Set theme, labels and title. |

The JSON manifest includes the requested and actual layouts, width and height. Rust applications can reuse a fitted [`lens_svg::Renderer`](crates/lens-svg/src/lib.rs) to render multiple metrics from one selection.

## CLI output

`--json` emits a `rustc-lens.cli/1` response. List responses include `results`, `total`, `offset` and `next_offset`. Use `--limit N` and `--offset N` for paging. `--select FIELD,...` accepts dotted paths.

`scan -o -` writes the raw report. Omit `--json` when writing an SVG to stdout.

Exit codes are 0 for success, 2 for a request error and 3 for a scan, report or I/O failure. With `--json`, the final stderr line contains `error.code` and `error.message` on failure.

## Development

Run `cargo test --locked --offline` for the core, CLI and SVG tests or `./scan.sh --self-test` for the full suite including compiler scans. With `jsdom` and `@napi-rs/canvas` installed, run `node viewer/test.cjs` to test the interactive viewer.

### Dev container

Both configurations use rootless Podman and include the pinned nightly, `rustc-dev` and `llvm-tools`. Run these commands in Bash from the repository root with the Dev Containers CLI installed. For the Rust-only container, set `config=.devcontainer/rust/devcontainer.json` in the first line.

```bash
config=.devcontainer/devcontainer.json
args=(--workspace-folder "$PWD" --config "$PWD/$config" --docker-path podman)
devcontainer up "${args[@]}"
devcontainer exec "${args[@]}" bash -i
```

The default container includes Codex. Run [`codex login --device-auth`](https://learn.chatgpt.com/docs/auth#login-on-headless-devices) on first use, then `codex`. Interactive Bash routes Codex through the IPv4 proxy. A dedicated volume preserves `~/.codex` across rebuilds.
