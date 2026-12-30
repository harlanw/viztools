use crate::{object, Value};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Site {
    pub file: String,
    pub line: u64,
    pub column: u64,
}

impl Site {
    pub fn record(&self) -> Value {
        object!("file"=>&self.file, "line"=>self.line, "column"=>self.column)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    Direct,
    Virtual,
    Pointer,
    Closure,
    Generic,
    Shim,
    Unknown,
}

impl Dispatch {
    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Virtual => "virtual",
            Self::Pointer => "pointer",
            Self::Closure => "closure",
            Self::Generic => "generic",
            Self::Shim => "shim",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_dynamic(self) -> Option<bool> {
        match self {
            Self::Pointer | Self::Virtual => Some(true),
            Self::Closure | Self::Direct | Self::Shim => Some(false),
            Self::Generic | Self::Unknown => None,
        }
    }
}

#[derive(Debug)]
pub struct CallSite {
    pub site: Site,
    pub name: String,
    pub target: Option<String>,
    pub declared: Option<String>,
    pub target_crate: Option<String>,
    pub dispatch: Dispatch,
}

impl CallSite {
    pub fn record(&self, caller: &str) -> Value {
        let mut row = self.site.record();
        row.extend(object!(
            "name"=>&self.name, "caller"=>caller, "target"=>self.target.as_deref(),
            "declared"=>self.declared.as_deref(), "target_crate"=>self.target_crate.as_deref(),
            "dispatch"=>self.dispatch.label()
        ));
        row
    }
}

#[derive(Debug)]
pub struct Field {
    pub id: String,
    pub type_id: String,
    pub name: String,
    pub sites: Vec<Site>,
}

impl Field {
    pub fn record(&self) -> Value {
        object!("field_id"=>&self.id, "type_id"=>&self.type_id, "field"=>&self.name,
                "sites"=>Value::array(self.sites.iter().map(Site::record)))
    }
}

#[derive(Debug)]
pub struct Event {
    pub site: Site,
    pub kind: String,
    pub detail: String,
    pub depth: Option<u64>,
    pub bytes: Option<u64>,
    pub subject: Option<String>,
}

impl Event {
    pub fn record(&self) -> Value {
        let mut row = self.site.record();
        row.set("kind", &self.kind);
        row.set("detail", &self.detail);
        if let Some(depth) = self.depth {
            row.set("depth", depth);
        }
        if let Some(id) = &self.subject {
            row.set("subject", id);
        }
        if matches!(self.kind.as_str(), "copy" | "bulk-copy") {
            row.set("bytes", self.bytes);
        }
        row
    }
}

#[derive(Debug)]
pub struct CloneSite {
    pub site: Site,
    pub receiver: String,
    pub known_copy: bool,
}

impl CloneSite {
    pub fn record(&self) -> Value {
        let mut row = self.site.record();
        row.set("receiver", &self.receiver);
        row.set("known_copy", self.known_copy);
        row
    }
}

#[derive(Debug)]
pub struct Instance {
    pub symbol: String,
    pub instance: String,
    pub linked_bytes: Option<u64>,
}

impl Instance {
    pub fn record(&self) -> Value {
        object!("symbol"=>&self.symbol, "instance"=>&self.instance, "linked_bytes"=>self.linked_bytes)
    }
}

#[derive(Debug)]
pub struct Definition {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub site: Site,
    pub crate_name: String,
    pub crate_id: String,
    pub module: String,
    pub module_id: String,
    pub expressions: u64,
    pub branches: u64,
    pub macro_expressions: u64,
    pub macros: BTreeMap<String, u64>,
    pub calls: Vec<CallSite>,
    pub fields: Vec<Field>,
    pub events: Vec<Event>,
    pub clones: Vec<CloneSite>,
    pub instances: Vec<Instance>,
}

impl Definition {
    pub fn macro_only(&self) -> bool {
        self.expressions > 0 && self.expressions == self.macro_expressions
    }

    pub fn identity(&self) -> Value {
        let mut row = self.site.record();
        row.extend(
            object!("id"=>&self.id, "name"=>&self.name, "kind"=>&self.kind,
                          "crate"=>&self.crate_name, "module"=>&self.module),
        );
        row
    }

    pub fn macro_counts(&self) -> Value {
        Value::Object(
            self.macros
                .iter()
                .map(|(k, v)| (k.clone(), (*v).into()))
                .collect(),
        )
    }
}

pub struct Report {
    pub rustc: String,
    pub binary: Option<String>,
    pub build: Value,
    pub bodies: Vec<Definition>,
}
