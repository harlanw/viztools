use super::Reducer;
use crate::{
    analysis::Workspace,
    model::{CallSite, Definition},
    Error, Result,
};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Locality {
    #[default]
    Workspace,
    Classified,
}

impl FromStr for Locality {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "workspace" => Ok(Self::Workspace),
            "classified" => Ok(Self::Classified),
            _ => Err(Error::request("Use --locality workspace or classified")),
        }
    }
}

impl Locality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Classified => "classified",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum CallMetric {
    Count,
    Dispatch,
    ModuleLocality,
    FileLocality,
}

impl CallMetric {
    pub(super) fn collect(
        self,
        body: &Definition,
        workspace: &Workspace,
        locality: Locality,
        out: &mut Reducer<'_>,
    ) -> Result<()> {
        for call in &body.calls {
            let target = workspace.target(call);
            let matched = self.contribution(locality, body, call, target);
            out.push(body, matched.map(u64::from), || {
                let mut row = call.record(&body.id);
                if let Some(peer) = target {
                    row.set("target_file", &peer.site.file);
                    row.set("target_module", &peer.module);
                }
                row
            })?;
        }
        Ok(())
    }

    fn contribution(
        self,
        locality: Locality,
        caller: &Definition,
        call: &CallSite,
        target: Option<&Definition>,
    ) -> Option<bool> {
        match self {
            Self::Count => Some(true),
            Self::Dispatch => call.dispatch.is_dynamic(),
            Self::FileLocality => target.map(|peer| peer.site.file == caller.site.file),
            Self::ModuleLocality => {
                if let Some(peer) = target {
                    return Some(peer.module_id == caller.module_id);
                }
                let other_crate = call
                    .target_crate
                    .as_ref()
                    .is_some_and(|id| id != &caller.crate_id);
                (locality == Locality::Classified && other_crate).then_some(false)
            }
        }
    }
}
