#![feature(rustc_private)]
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_span;
extern crate rustc_trait_selection;
extern crate serde;
extern crate serde_json;

mod concurrency;
mod effects;
mod hir;
mod mir;
mod model;

use model::{key, CrateFacts, Instance};
use rustc_driver::{Callbacks, Compilation};
use rustc_hir::def::DefKind;
use rustc_interface::interface::Compiler;
use rustc_middle::{
    mir::mono::MonoItem,
    ty::{InstanceKind, TyCtxt},
};
use rustc_span::def_id::LOCAL_CRATE;
use std::{
    env,
    fs::File,
    io::{BufWriter, Write},
    path::PathBuf,
};

impl CrateFacts {
    fn collect(tcx: TyCtxt<'_>, name: String) -> Self {
        let mut features: Vec<_> = tcx
            .sess
            .psess
            .config
            .iter()
            .filter(|(k, _)| k.as_str() == "feature")
            .filter_map(|(_, v)| v.map(|x| x.to_string()))
            .collect();
        features.sort();
        let bodies = tcx
            .hir_body_owners()
            .filter_map(|local| {
                let id = local.to_def_id();
                let role = match tcx.def_kind(id) {
                    DefKind::Fn => "free",
                    DefKind::AssocFn if tcx.associated_item(id).fn_has_self_parameter => "method",
                    DefKind::AssocFn => "assoc",
                    _ => return None,
                };
                Some(hir::HirCollector::collect(tcx, local, role))
            })
            .collect();
        let mut facts = Self {
            name,
            crate_id: key(tcx, LOCAL_CRATE.as_def_id()),
            manifest: env::var("CARGO_MANIFEST_DIR").unwrap_or_default(),
            target: tcx.sess.target.llvm_target.to_string(),
            features,
            bodies,
            instances: Vec::new(),
        };
        if tcx.sess.opts.output_types.should_codegen() {
            for unit in tcx.collect_and_partition_mono_items(()).codegen_units {
                for item in unit.items().keys() {
                    let MonoItem::Fn(instance) = *item else {
                        continue;
                    };
                    let InstanceKind::Item(id) = instance.def else {
                        continue;
                    };
                    if matches!(tcx.def_kind(id), DefKind::Fn | DefKind::AssocFn) {
                        facts.instances.push(Instance {
                            owner: key(tcx, id),
                            symbol: tcx.symbol_name(instance).name.into(),
                            instance: instance.to_string(),
                        });
                    }
                }
            }
        }
        facts
    }
}

struct Lens;
impl Callbacks for Lens {
    fn config(&mut self, config: &mut rustc_interface::interface::Config) {
        mir::install(config);
    }

    fn after_analysis<'tcx>(&mut self, _: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        let name = tcx.crate_name(LOCAL_CRATE).to_string();
        if name.starts_with("build_script_") || name == "___" {
            return Compilation::Continue;
        }
        let dir = PathBuf::from(env::var_os("LENS_DIR").expect("set LENS_DIR"));
        let path = dir.join(format!("{}-{}.json", name, std::process::id()));
        let mut out = BufWriter::new(File::create(path).unwrap());
        serde_json::to_writer(&mut out, &CrateFacts::collect(tcx, name)).unwrap();
        out.flush().unwrap();
        Compilation::Continue
    }
}

fn main() {
    let mut args: Vec<String> = env::args().skip(1).collect();
    if !args
        .iter()
        .any(|a| a == "--sysroot" || a.starts_with("--sysroot="))
    {
        if let Ok(root) = env::var("LENS_SYSROOT") {
            args.extend(["--sysroot".into(), root]);
        }
    }
    std::process::exit(rustc_driver::catch_with_exit_code(|| {
        rustc_driver::run_compiler(&args, &mut Lens)
    }));
}
