mod library;

use crate::effects::Api;
use rustc_middle::ty::{self, TyCtxt, TypeVisitableExt};
use rustc_span::def_id::DefId;
use rustc_trait_selection::infer::{InferCtxt, InferCtxtExt, TyCtxtInferExt};
use std::cell::OnceCell;

#[derive(Clone, Copy)]
pub enum Operation {
    Future,
    Task,
    Thread,
    Synchronize,
}

impl Operation {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Future => "future-call",
            Self::Task => "task",
            Self::Thread => "thread",
            Self::Synchronize => "synchronize",
        }
    }
}

#[derive(Default)]
pub struct Detector<'tcx>(OnceCell<InferCtxt<'tcx>>);

impl<'tcx> Detector<'tcx> {
    pub fn call(
        &self,
        tcx: TyCtxt<'tcx>,
        env: ty::TypingEnv<'tcx>,
        api: Option<&Api>,
        result: Option<ty::Ty<'tcx>>,
    ) -> Option<Operation> {
        let result = result?;
        api.and_then(library::classify)
            .or_else(|| self.future(tcx, env, result))
    }

    fn future(
        &self,
        tcx: TyCtxt<'tcx>,
        env: ty::TypingEnv<'tcx>,
        result: ty::Ty<'tcx>,
    ) -> Option<Operation> {
        let future = tcx.lang_items().future_trait()?;
        if result.has_escaping_bound_vars()
            || !matches!(
                result.kind(),
                ty::Adt(..)
                    | ty::Alias(..)
                    | ty::Param(..)
                    | ty::Dynamic(..)
                    | ty::Ref(..)
                    | ty::Coroutine(..)
            )
        {
            return None;
        }
        let infcx = self.0.get_or_init(|| {
            tcx.infer_ctxt()
                .ignoring_regions()
                .build_with_typing_env(env)
                .0
        });
        infcx
            .type_implements_trait(future, [result], env.param_env)
            .must_apply_modulo_regions()
            .then_some(Operation::Future)
    }
}

pub fn combinator(tcx: TyCtxt<'_>, id: DefId) -> Option<Operation> {
    let name = tcx.opt_item_name(id)?;
    match (tcx.crate_name(id.krate).as_str(), name.as_str()) {
        (
            "tokio" | "futures" | "futures_util" | "futures_macro",
            "join" | "try_join" | "select" | "select_biased",
        ) => Some(Operation::Task),
        ("crossbeam_channel", "select" | "select_biased") => Some(Operation::Synchronize),
        _ => None,
    }
}
