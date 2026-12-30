use crate::{effects::Api, model::Event};
use rustc_middle::{
    mir::{self, visit::Visitor, Location, Operand, StatementKind, TerminatorKind},
    ty::{self, TyCtxt},
};
use rustc_span::def_id::LocalDefId;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

static EVENTS: LazyLock<Mutex<HashMap<LocalDefId, Vec<Event>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn install(config: &mut rustc_interface::interface::Config) {
    config.override_queries = Some(|_, providers| {
        providers.mir_drops_elaborated_and_const_checked = |tcx, owner| {
            let default =
                rustc_interface::DEFAULT_QUERY_PROVIDERS.mir_drops_elaborated_and_const_checked;
            let result = default(tcx, owner);
            if tcx.def_kind(owner).is_fn_like() {
                let body = result.borrow();
                if body.tainted_by_errors.is_none() {
                    let events = MirCollector::measure(tcx, owner, &body);
                    EVENTS.lock().unwrap().insert(owner, events);
                }
            }
            result
        };
    });
}

pub struct MirCollector<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    body: &'a mir::Body<'tcx>,
    env: ty::TypingEnv<'tcx>,
    events: &'a mut Vec<Event>,
}

impl<'a, 'tcx> MirCollector<'a, 'tcx> {
    pub fn collect(tcx: TyCtxt<'tcx>, owner: LocalDefId, events: &mut Vec<Event>) {
        let _ = tcx.mir_drops_elaborated_and_const_checked(owner);
        if let Some(measured) = EVENTS.lock().unwrap().remove(&owner) {
            events.extend(measured);
        } else {
            events.push(Event::new(
                tcx,
                tcx.def_span(owner),
                "mir-unavailable",
                "missing MIR",
            ));
        }
    }

    fn measure(tcx: TyCtxt<'tcx>, owner: LocalDefId, body: &mir::Body<'tcx>) -> Vec<Event> {
        let env = ty::TypingEnv::post_analysis(tcx, owner.to_def_id());
        let mut events = Vec::new();
        let mut pass = MirCollector {
            tcx,
            body,
            env,
            events: &mut events,
        };
        for (block, data) in body.basic_blocks.iter_enumerated() {
            if !data.is_cleanup {
                pass.visit_basic_block_data(block, data);
            }
        }
        events
    }

    fn copy(&mut self, loc: Location, ty: ty::Ty<'tcx>, count: Option<u64>, bulk: bool) {
        let kind = if bulk { "bulk-copy" } else { "copy" };
        let span = self.body.source_info(loc).span;
        let mut event = Event::new(self.tcx, span, kind, ty);
        event.bytes = count.and_then(|n| {
            let layout = self.tcx.layout_of(self.env.as_query_input(ty)).ok()?;
            if !layout.is_sized() {
                return None;
            }
            n.checked_mul(layout.size.bytes())
        });
        self.events.push(event);
    }

    fn pointer_copy(&mut self, loc: Location, src: &Operand<'tcx>, count: &Operand<'tcx>) {
        let Some(elem) = src.ty(self.body, self.tcx).builtin_deref(true) else {
            return;
        };
        let n = count
            .constant()
            .and_then(|c| c.const_.try_eval_target_usize(self.tcx, self.env));
        self.copy(loc, elem, n, true);
    }
}

impl<'tcx> Visitor<'tcx> for MirCollector<'_, 'tcx> {
    fn visit_operand(&mut self, op: &Operand<'tcx>, loc: Location) {
        if let Operand::Copy(_) = op {
            self.copy(loc, op.ty(self.body, self.tcx), Some(1), false);
        }
        self.super_operand(op, loc);
    }

    fn visit_statement(&mut self, stmt: &mir::Statement<'tcx>, loc: Location) {
        if let StatementKind::Intrinsic(intrinsic) = &stmt.kind {
            if let mir::NonDivergingIntrinsic::CopyNonOverlapping(op) = &**intrinsic {
                self.pointer_copy(loc, &op.src, &op.count);
            }
        }
        self.super_statement(stmt, loc);
    }

    fn visit_terminator(&mut self, term: &mir::Terminator<'tcx>, loc: Location) {
        let tcx = self.tcx;
        match &term.kind {
            TerminatorKind::Call { func, args, .. } => {
                if let Some((id, _)) = func.const_fn_def() {
                    if matches!(tcx.crate_name(id.krate).as_str(), "core" | "std" | "alloc") {
                        let api = Api::new(tcx, id);
                        match api.name.as_str() {
                            "copy" | "copy_nonoverlapping"
                                if args.len() == 3
                                    && (api.path.contains("::ptr::")
                                        || api.path.contains("::intrinsics::")) =>
                            {
                                self.pointer_copy(loc, &args[0].node, &args[2].node);
                            }
                            "copy_from_slice" | "copy_within" if api.owner == "slice" => {
                                self.events.push(Event::new(
                                    tcx,
                                    term.source_info.span,
                                    "bulk-copy",
                                    api.path,
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
            TerminatorKind::Drop { place, .. } => {
                let ty = place.ty(self.body, tcx).ty;
                if let ty::Adt(adt, _) = ty.kind() {
                    if tcx.crate_name(adt.did().krate).as_str() == "alloc"
                        && matches!(
                            tcx.item_name(adt.did()).as_str(),
                            "Box" | "Vec" | "String" | "Arc" | "Rc"
                        )
                    {
                        self.events
                            .push(Event::new(tcx, term.source_info.span, "owner-drop", ty));
                    }
                }
            }
            _ => {}
        }
        self.super_terminator(term, loc);
    }
}
