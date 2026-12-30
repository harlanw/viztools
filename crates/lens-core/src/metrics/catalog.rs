use super::{
    calls::CallMetric,
    events::EventMetric,
    structure::{InstanceMetric, StructuralMetric},
};
use crate::{object, Error, Result, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reduction {
    Sum,
    Ratio,
    Max,
    Distinct,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Source {
    Structure(StructuralMetric),
    Calls(CallMetric),
    Events(EventMetric),
    Instances(InstanceMetric),
}

#[derive(Debug)]
pub struct Metric {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub description: &'static str,
    pub reduction: Reduction,
    pub events: &'static [&'static str],
    pub estimate: bool,
    pub inclusive: bool,
    pub(super) source: Source,
}

impl Metric {
    pub fn supports_rate(&self) -> bool {
        !matches!(self.reduction, Reduction::Ratio | Reduction::Max)
            && !matches!(
                self.source,
                Source::Structure(StructuralMetric::Size | StructuralMetric::Branches)
            )
    }

    pub(super) fn requires_binary(&self) -> bool {
        matches!(
            self.source,
            Source::Instances(InstanceMetric::MachineCodeSize)
        )
    }

    pub fn is_locality(&self) -> bool {
        matches!(
            self.source,
            Source::Calls(CallMetric::ModuleLocality | CallMetric::FileLocality)
        )
    }

    pub fn get(name: &str) -> Result<&'static Self> {
        METRICS.iter().find(|m| m.key == name).ok_or_else(|| {
            Error::new(
                "unknown_metric",
                format!("Unknown metric {name}. Run 'lens metrics'."),
            )
        })
    }

    pub fn describe(&self) -> Value {
        let reduction = match self.reduction {
            Reduction::Sum => "sum",
            Reduction::Ratio => "ratio",
            Reduction::Max => "max",
            Reduction::Distinct => "distinct",
        };
        object!("metric"=>self.key, "label"=>self.label, "unit"=>self.unit, "description"=>self.description,
            "reduction"=>reduction, "estimate"=>self.estimate,
            "inclusive"=>self.inclusive, "supports_rate"=>self.supports_rate(),
            "events"=>Value::array(self.events.iter().copied()))
    }

    const fn new(
        key: &'static str,
        label: &'static str,
        unit: &'static str,
        description: &'static str,
        source: Source,
    ) -> Self {
        Self {
            key,
            label,
            unit,
            description,
            source,
            reduction: Reduction::Sum,
            events: &[],
            estimate: false,
            inclusive: true,
        }
    }
    const fn for_events(
        key: &'static str,
        label: &'static str,
        unit: &'static str,
        description: &'static str,
        metric: EventMetric,
        kinds: &'static [&'static str],
    ) -> Self {
        let mut spec = Self::new(key, label, unit, description, Source::Events(metric));
        spec.events = kinds;
        if matches!(metric, EventMetric::Depth) {
            spec.reduction = Reduction::Max;
        }
        spec
    }
    const fn estimate(mut self) -> Self {
        self.estimate = true;
        self
    }
    const fn direct(mut self) -> Self {
        self.inclusive = false;
        self
    }
    const fn reduce(mut self, op: Reduction) -> Self {
        self.reduction = op;
        self
    }
}

pub static METRICS: &[Metric] = &[
    Metric::for_events(
        "async-threading",
        "Async threading",
        "sites",
        "Async definitions and blocks, awaits, future-producing calls, tasks, threads and synchronization",
        EventMetric::Sites,
        &["async", "await", "future-call", "task", "thread", "synchronize"],
    )
    .estimate(),
    Metric::new(
        "branches",
        "Branches",
        "sites",
        "HIR if expressions and explicit match arms",
        Source::Structure(StructuralMetric::Branches),
    ),
    Metric::new(
        "calls",
        "Calls",
        "sites",
        "Recorded calls, including repeated sites",
        Source::Calls(CallMetric::Count),
    ),
    Metric::new(
        "module-locality",
        "Call locality (module)",
        "%",
        "Share of calls to the same defining module. Classified mode also counts unlinked calls to known other crates as nonlocal",
        Source::Calls(CallMetric::ModuleLocality),
    )
    .reduce(Reduction::Ratio)
    .direct(),
    Metric::new(
        "file-locality",
        "Call locality (files)",
        "%",
        "Share of calls to the same source file. Both modes require a target in the report",
        Source::Calls(CallMetric::FileLocality),
    )
    .reduce(Reduction::Ratio)
    .direct(),
    Metric::new(
        "clone-on-copy",
        "Clone on copy",
        "sites",
        "Clone sites where Self: Copy is proven",
        Source::Structure(StructuralMetric::CopyClones),
    ),
    Metric::new(
        "clone-sites",
        "Clone sites",
        "sites",
        "Resolved Clone::clone calls",
        Source::Structure(StructuralMetric::Clones),
    ),
    Metric::for_events(
        "copies",
        "Copies",
        "sites",
        "MIR Copy operands and recognized bulk copy operations",
        EventMetric::MirSites,
        &["copy", "bulk-copy"],
    ),
    Metric::for_events(
        "copy-volume",
        "Copy volume",
        "bytes",
        "Known MIR copy operand and bulk transfer sizes",
        EventMetric::CopyBytes,
        &["copy", "bulk-copy"],
    )
    .estimate(),
    Metric::new(
        "dynamic-dispatch",
        "Dynamic dispatch",
        "%",
        "Virtual and function-pointer calls / classified call sites",
        Source::Calls(CallMetric::Dispatch),
    )
    .reduce(Reduction::Ratio),
    Metric::new(
        "fields",
        "Fields",
        "fields",
        "Distinct field identities",
        Source::Structure(StructuralMetric::Fields),
    )
    .reduce(Reduction::Distinct),
    Metric::for_events(
        "global-borrows",
        "Global borrows",
        "sites",
        "Static address/borrow sites without proven access",
        EventMetric::Sites,
        &["global-borrow"],
    ),
    Metric::for_events(
        "global-reads",
        "Global reads",
        "sites",
        "Direct static reads including recognized atomic loads/RMW",
        EventMetric::Sites,
        &["global-read"],
    ),
    Metric::for_events(
        "global-writes",
        "Global writes",
        "sites",
        "Direct static writes including atomic stores/RMW attempts",
        EventMetric::Sites,
        &["global-write"],
    ),
    Metric::for_events(
        "heap-allocations",
        "Heap allocations",
        "sites",
        "Explicit allocator and recognized heap constructor sites",
        EventMetric::Sites,
        &["allocate", "reallocate"],
    )
    .estimate(),
    Metric::new(
        "machine-code-size",
        "Machine Code Size",
        "bytes",
        "Sum of matched function symbol sizes in the selected binary",
        Source::Instances(InstanceMetric::MachineCodeSize),
    ),
    Metric::new(
        "macro-expressions",
        "Macro expressions",
        "expressions",
        "Expressions attributed to the outermost macro",
        Source::Structure(StructuralMetric::Macros),
    )
    .estimate(),
    Metric::for_events(
        "max-branch-depth",
        "Max branch depth",
        "levels",
        "Maximum nested HIR if/match depth",
        EventMetric::Depth,
        &["branch"],
    )
    .direct(),
    Metric::for_events(
        "max-loop-depth",
        "Max loop depth",
        "levels",
        "Nested for, while and loop depth excluding await",
        EventMetric::Depth,
        &["loop"],
    )
    .direct(),
    Metric::new(
        "monomorphizations",
        "Monomorphizations",
        "symbols",
        "Distinct compiled versions of a function collected by rustc",
        Source::Instances(InstanceMetric::Count),
    )
    .reduce(Reduction::Distinct),
    Metric::for_events(
        "possible-allocations",
        "Possible allocations",
        "sites",
        "Recognized capacity-dependent allocation sites",
        EventMetric::Sites,
        &["possible-allocation"],
    )
    .estimate(),
    Metric::for_events(
        "possible-frees",
        "Possible frees",
        "sites",
        "Known owning type drops or reallocations",
        EventMetric::MirSites,
        &["owner-drop", "reallocate"],
    )
    .estimate(),
    Metric::for_events(
        "possible-io",
        "Possible io",
        "sites",
        "Selected high-level filesystem calls, excluded from syscalls",
        EventMetric::Sites,
        &["possible-io"],
    )
    .estimate(),
    Metric::new(
        "size",
        "Size",
        "expressions",
        "Expanded HIR expressions including nested closures",
        Source::Structure(StructuralMetric::Size),
    ),
    Metric::for_events(
        "syscalls",
        "Syscalls",
        "sites",
        "Recognized inline trap instructions and foreign syscall wrapper calls",
        EventMetric::Sites,
        &["syscall-instruction", "syscall-wrapper"],
    )
    .estimate(),
];
