use super::Reducer;
use crate::{model::Definition, Result};

#[derive(Clone, Copy, Debug)]
pub(super) enum EventMetric {
    Sites,
    MirSites,
    CopyBytes,
    Depth,
}

impl EventMetric {
    pub(super) fn collect(
        self,
        body: &Definition,
        kinds: &[&str],
        out: &mut Reducer<'_>,
    ) -> Result<()> {
        let requires_mir = matches!(self, Self::MirSites | Self::CopyBytes);
        for event in &body.events {
            let amount = match event.kind.as_str() {
                "mir-unavailable" if requires_mir => None,
                kind if !kinds.contains(&kind) => continue,
                _ => match self {
                    Self::Sites | Self::MirSites => Some(1),
                    Self::CopyBytes => event.bytes,
                    Self::Depth => event.depth,
                },
            };
            out.push(body, amount, || event.record())?;
        }
        Ok(())
    }
}
