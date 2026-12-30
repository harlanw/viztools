use super::Reducer;
use crate::{
    model::{Definition, Event},
    Result, Value,
};

#[derive(Clone, Copy, Debug)]
pub(super) enum StructuralMetric {
    Size,
    Macros,
    Branches,
    Clones,
    CopyClones,
    Fields,
}

impl StructuralMetric {
    pub(super) fn collect<'a>(self, body: &'a Definition, out: &mut Reducer<'a>) -> Result<()> {
        match self {
            Self::Size => out.push(body, Some(body.expressions), || body.site.record()),
            Self::Macros => out.push(body, Some(body.macro_expressions), || {
                let mut row = body.site.record();
                row.set("macros", body.macro_counts());
                row
            }),
            Self::Branches => out.push(body, Some(body.branches), || Self::branch_sites(body)),
            Self::Clones | Self::CopyClones => self.clones(body, out),
            Self::Fields => {
                for field in &body.fields {
                    out.push_distinct(body, &field.id, Some(1), || field.record())?;
                }
                Ok(())
            }
        }
    }

    fn branch_sites(body: &Definition) -> Value {
        let mut row = body.site.record();
        row.set("branches", body.branches);
        row.set("expressions", body.expressions);
        let sites = body.events.iter().filter(|event| event.kind == "branch");
        row.set("sites", Value::array(sites.map(Event::record)));
        row
    }

    fn clones(self, body: &Definition, out: &mut Reducer<'_>) -> Result<()> {
        for site in &body.clones {
            if matches!(self, Self::Clones) || site.known_copy {
                out.push(body, Some(1), || site.record())?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum InstanceMetric {
    Count,
    MachineCodeSize,
}

impl InstanceMetric {
    pub(super) fn collect<'a>(self, body: &'a Definition, out: &mut Reducer<'a>) -> Result<()> {
        for instance in &body.instances {
            let amount = match self {
                Self::Count => Some(1),
                Self::MachineCodeSize => instance.linked_bytes,
            };
            out.push_distinct(body, &instance.symbol, amount, || instance.record())?;
        }
        Ok(())
    }
}
