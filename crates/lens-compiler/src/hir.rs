use crate::{concurrency, effects::Api, mir::MirCollector, model::*};
use rustc_hir::{
    self as hir,
    def::{DefKind, Res},
    intravisit::{self, Visitor},
    ExprKind as E,
};
use rustc_middle::ty::{self, TyCtxt};
use rustc_span::{
    def_id::{DefId, LocalDefId},
    hygiene::{DesugaringKind, ExpnKind},
    Span,
};
use std::collections::{BTreeMap, HashSet};

pub struct HirCollector<'tcx> {
    tcx: TyCtxt<'tcx>,
    types: &'tcx ty::TypeckResults<'tcx>,
    env: ty::TypingEnv<'tcx>,
    body: Function,
    concurrency: concurrency::Detector<'tcx>,
    combinators: HashSet<(DefId, Span)>,
    fields: BTreeMap<String, Field>,
    branch_depth: u32,
    loop_depth: u32,
    owners: Vec<LocalDefId>,
}

impl<'tcx> HirCollector<'tcx> {
    pub fn collect(tcx: TyCtxt<'tcx>, local: LocalDefId, kind: &'static str) -> Function {
        let id = local.to_def_id();
        let module = tcx.parent_module_from_def_id(local).to_def_id();
        let name = tcx.crate_name(id.krate);
        let path = if module.is_crate_root() {
            name.to_string()
        } else {
            format!("{name}::{}", tcx.def_path_str(module))
        };
        let body = Function {
            id: key(tcx, id),
            name: tcx.def_path_str(id),
            kind,
            module_id: key(tcx, module),
            module: path,
            site: Site::new(tcx, tcx.def_span(id)),
            expressions: 0,
            branches: 0,
            macros: BTreeMap::new(),
            fields: vec![],
            calls: vec![],
            clones: vec![],
            events: vec![],
        };
        let mut pass = Self {
            tcx,
            types: tcx.typeck(local),
            env: ty::TypingEnv::post_analysis(tcx, id),
            body,
            concurrency: concurrency::Detector::default(),
            combinators: HashSet::new(),
            fields: BTreeMap::new(),
            branch_depth: 0,
            loop_depth: 0,
            owners: vec![local],
        };
        if tcx.asyncness(id).is_async() {
            pass.event(tcx.def_span(id), "async", "async fn");
        }
        pass.visit_body(tcx.hir_body_owned_by(local));
        pass.body.fields = pass.fields.into_values().collect();
        for owner in pass.owners {
            MirCollector::collect(tcx, owner, &mut pass.body.events);
        }
        pass.body
    }

    fn event(&mut self, span: Span, kind: &'static str, detail: impl ToString) -> &mut Event {
        self.body
            .events
            .push(Event::new(self.tcx, span, kind, detail));
        self.body.events.last_mut().unwrap()
    }

    fn field(&mut self, adt: DefId, field: DefId, span: Span) {
        let tcx = self.tcx;
        let field_id = key(tcx, field);
        let record = self
            .fields
            .entry(field_id.clone())
            .or_insert_with(|| Field {
                field_id,
                type_id: key(tcx, adt),
                field: format!(
                    "{}.{}",
                    tcx.def_path_str(tcx.parent(field)),
                    tcx.item_name(field)
                ),
                sites: vec![],
            });
        record.sites.push(Site::new(tcx, span));
    }

    fn global(&mut self, e: &hir::Expr<'_>, id: DefId) {
        let mut place = e.hir_id;
        let mut access = Some((true, false));
        for (_, node) in self.tcx.hir_parent_iter(place) {
            let hir::Node::Expr(parent) = node else { break };
            match parent.kind {
                E::Field(base, _) | E::Index(base, _, _) if base.hir_id == place => {
                    place = parent.hir_id;
                    continue;
                }
                E::Assign(lhs, ..) if lhs.hir_id == place => access = Some((false, true)),
                E::AssignOp(_, lhs, _) if lhs.hir_id == place => access = Some((true, true)),
                E::AddrOf(..) => access = None,
                E::MethodCall(_, recv, ..) if recv.hir_id == place => {
                    if let Some(method) = self.types.type_dependent_def_id(parent.hir_id) {
                        let api = Api::new(self.tcx, method);
                        if api.atomic() {
                            access = api.atomic_access();
                        } else if self.types.expr_ty_adjusted(recv).is_ref() {
                            access = None;
                        }
                    }
                }
                _ => {}
            }
            break;
        }
        let name = self.tcx.def_path_str(id);
        let (read, write) = access.unwrap_or_default();
        for (record, kind) in [
            (read, "global-read"),
            (write, "global-write"),
            (access.is_none(), "global-borrow"),
        ] {
            if record {
                let subject = key(self.tcx, id);
                self.event(e.span, kind, &name).subject = Some(subject);
            }
        }
    }

    fn call(
        &mut self,
        id: DefId,
        args: ty::GenericArgsRef<'tcx>,
        span: Span,
        result: Option<ty::Ty<'tcx>>,
    ) {
        let tcx = self.tcx;
        let api = Api::new(tcx, id);
        let trait_id = tcx.trait_of_item(id);
        if trait_id.is_some() && trait_id == tcx.lang_items().clone_trait() && api.name == "clone" {
            if let Some(t) = args.types().next() {
                self.body.clones.push(CloneSite {
                    site: Site::new(tcx, span),
                    receiver: t.to_string(),
                    known_copy: tcx.type_is_copy_modulo_regions(self.env, t),
                });
            }
        }
        if let Some(kind) = api.effect() {
            self.event(span, kind, &api.path).subject = Some(key(tcx, id));
        }
        if let Some(op) = self.concurrency.call(tcx, self.env, Some(&api), result) {
            self.event(span, op.kind(), &api.path).subject = Some(key(tcx, id));
        }
        let (dispatch, target) = if trait_id.is_none() {
            ("direct", Some(id))
        } else {
            match ty::Instance::try_resolve(tcx, self.env, id, args) {
                Ok(Some(instance)) => match instance.def {
                    ty::InstanceKind::Virtual(..) => ("virtual", None),
                    ty::InstanceKind::FnPtrShim(..) => ("pointer", None),
                    ty::InstanceKind::Item(def) => ("direct", Some(def)),
                    _ => ("shim", None),
                },
                Ok(None) => ("generic", None),
                Err(_) => ("unknown", None),
            }
        };
        self.body.calls.push(Call {
            site: Site::new(tcx, span),
            name: api.path,
            declared: Some(key(tcx, id)),
            target: target.map(|d| key(tcx, d)),
            target_crate: target.map(|d| key(tcx, d.krate.as_def_id())),
            dispatch,
        });
    }

    fn callee(&mut self, callee: &hir::Expr<'tcx>, result: Option<ty::Ty<'tcx>>) {
        let ty = self.types.expr_ty(callee);
        let dispatch = match *ty.peel_refs().kind() {
            ty::FnDef(id, args) => return self.call(id, args, callee.span, result),
            ty::FnPtr(..) => "pointer",
            ty::Closure(..) | ty::CoroutineClosure(..) => "closure",
            ty::Dynamic(..) => "virtual",
            ty::Param(..) => "generic",
            _ => "unknown",
        };
        if let Some(op) = self.concurrency.call(self.tcx, self.env, None, result) {
            self.event(callee.span, op.kind(), ty);
        }
        self.body.calls.push(Call {
            site: Site::new(self.tcx, callee.span),
            name: ty.to_string(),
            dispatch,
            target: None,
            declared: None,
            target_crate: None,
        });
    }

    fn branch(&mut self, span: Span, detail: &str) {
        self.body.branches += 1;
        self.event(span, "branch", detail).depth = Some(self.branch_depth);
    }

    fn inspect(&mut self, e: &'tcx hir::Expr<'tcx>, in_combinator: bool) {
        let explicit = !in_combinator && e.span.desugaring_kind().is_none();
        match e.kind {
            E::Field(base, ident) => {
                let ty = self.types.expr_ty_adjusted(base).peel_refs();
                if let ty::Adt(adt, _) = *ty.kind() {
                    if let Some(idx) = self.types.opt_field_index(e.hir_id) {
                        if !adt.is_enum() {
                            self.field(
                                adt.did(),
                                adt.non_enum_variant().fields[idx].did,
                                ident.span,
                            );
                        }
                    }
                }
            }
            E::Struct(ref path, fields, _) => {
                if let ty::Adt(adt, _) = *self.types.expr_ty(e).kind() {
                    let variant = adt.variant_of_res(self.types.qpath_res(path, e.hir_id));
                    for f in fields {
                        if let Some(idx) = self.types.opt_field_index(f.hir_id) {
                            self.field(adt.did(), variant.fields[idx].did, f.ident.span);
                        }
                    }
                }
            }
            E::Path(ref path) => {
                if let Res::Def(DefKind::Static { .. }, id) = self.types.qpath_res(path, e.hir_id) {
                    self.global(e, id);
                }
            }
            E::MethodCall(seg, ..) => {
                if let Some(id) = self.types.type_dependent_def_id(e.hir_id) {
                    self.call(
                        id,
                        self.types.node_args(e.hir_id),
                        seg.ident.span,
                        explicit.then(|| self.types.expr_ty(e)),
                    );
                }
            }
            E::Call(callee, _) => self.callee(callee, explicit.then(|| self.types.expr_ty(e))),
            E::If(..) => {
                self.branch_depth += 1;
                self.branch(e.span, "if");
            }
            E::Match(_, arms, hir::MatchSource::Normal | hir::MatchSource::Postfix) => {
                self.branch_depth += 1;
                for arm in arms {
                    self.branch(arm.span, "match arm");
                }
            }
            E::Loop(_, _, source, _) if !e.span.is_desugaring(DesugaringKind::Await) => {
                self.loop_depth += 1;
                self.event(e.span, "loop", source.name()).depth = Some(self.loop_depth);
            }
            E::Yield(_, hir::YieldSource::Await { .. }) if !in_combinator => {
                self.event(e.span, "await", ".await");
            }
            E::Closure(closure) if !in_combinator => {
                if let hir::ClosureKind::Coroutine(hir::CoroutineKind::Desugared(
                    hir::CoroutineDesugaring::Async,
                    source,
                )) = closure.kind
                {
                    if source != hir::CoroutineSource::Fn {
                        self.event(e.span, "async", format!("async {source}"));
                    }
                }
            }
            E::InlineAsm(asm) => {
                for piece in asm.template {
                    for line in piece.to_string().split(['\n', ';']) {
                        if let Some(op @ ("syscall" | "svc" | "ecall" | "sysenter")) =
                            line.split_whitespace().next()
                        {
                            self.event(e.span, "syscall-instruction", op);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl<'tcx> Visitor<'tcx> for HirCollector<'tcx> {
    fn visit_expr(&mut self, e: &'tcx hir::Expr<'tcx>) {
        self.body.expressions += 1;
        let mut outer = None;
        let mut combinator = None;
        for data in e.span.macro_backtrace() {
            if let ExpnKind::Macro(_, name) = data.kind {
                outer = Some(name);
                if let Some(id) = data.macro_def_id {
                    if let Some(op) = concurrency::combinator(self.tcx, id) {
                        combinator = Some((id, data.call_site, op));
                    }
                }
            }
        }
        if let Some(name) = outer {
            *self.body.macros.entry(name.to_string()).or_default() += 1;
        }
        if let Some((id, span, op)) = combinator {
            if self.combinators.insert((id, span)) {
                let detail = format!("{}!", self.tcx.def_path_str(id));
                self.event(span, op.kind(), detail).subject = Some(key(self.tcx, id));
            }
        }
        let depths = (self.branch_depth, self.loop_depth);
        self.inspect(e, combinator.is_some());
        intravisit::walk_expr(self, e);
        (self.branch_depth, self.loop_depth) = depths;
    }

    fn visit_nested_body(&mut self, b: hir::BodyId) {
        let owner = self.tcx.hir_body_owner_def_id(b);
        if self.tcx.def_kind(owner) == DefKind::Closure {
            self.owners.push(owner);
            let depths = (self.branch_depth, self.loop_depth);
            (self.branch_depth, self.loop_depth) = (0, 0);
            self.visit_body(self.tcx.hir_body(b));
            (self.branch_depth, self.loop_depth) = depths;
        }
    }
}
