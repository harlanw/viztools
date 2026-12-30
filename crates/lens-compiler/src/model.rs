use rustc_middle::ty::TyCtxt;
use rustc_span::{def_id::DefId, Span};
use serde::Serialize;

pub fn key(tcx: TyCtxt<'_>, id: DefId) -> String {
    tcx.def_path_hash(id).0.to_hex()
}

#[derive(Serialize)]
pub struct Site {
    pub file: String,
    pub line: usize,
    pub column: usize,
}

impl Site {
    pub fn new(tcx: TyCtxt<'_>, span: Span) -> Self {
        let pos = tcx
            .sess
            .source_map()
            .lookup_char_pos(span.source_callsite().lo());
        Self {
            file: pos.file.name.prefer_local().to_string(),
            line: pos.line,
            column: pos.col.0 + 1,
        }
    }
}

#[derive(Serialize)]
pub struct Call {
    #[serde(flatten)]
    pub site: Site,
    pub name: String,
    pub declared: Option<String>,
    pub target: Option<String>,
    pub target_crate: Option<String>,
    pub dispatch: &'static str,
}

#[derive(Serialize)]
pub struct CloneSite {
    #[serde(flatten)]
    pub site: Site,
    pub receiver: String,
    pub known_copy: bool,
}

#[derive(Serialize)]
pub struct Field {
    pub field_id: String,
    pub type_id: String,
    pub field: String,
    pub sites: Vec<Site>,
}

#[derive(Serialize)]
pub struct Event {
    #[serde(flatten)]
    pub site: Site,
    pub kind: &'static str,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

impl Event {
    pub fn new(tcx: TyCtxt<'_>, span: Span, kind: &'static str, detail: impl ToString) -> Self {
        Self {
            site: Site::new(tcx, span),
            kind,
            detail: detail.to_string(),
            depth: None,
            bytes: None,
            subject: None,
        }
    }
}

#[derive(Serialize)]
pub struct Function {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub module: String,
    pub module_id: String,
    #[serde(flatten)]
    pub site: Site,
    pub expressions: u32,
    pub branches: u32,
    pub macros: std::collections::BTreeMap<String, u32>,
    pub fields: Vec<Field>,
    pub calls: Vec<Call>,
    pub clones: Vec<CloneSite>,
    pub events: Vec<Event>,
}

#[derive(Serialize)]
pub struct Instance {
    pub owner: String,
    pub symbol: String,
    pub instance: String,
}

#[derive(Serialize)]
pub struct CrateFacts {
    pub name: String,
    pub crate_id: String,
    pub manifest: String,
    pub target: String,
    pub features: Vec<String>,
    pub bodies: Vec<Function>,
    pub instances: Vec<Instance>,
}
