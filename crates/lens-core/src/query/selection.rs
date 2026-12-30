use super::{QueryEngine, Rows, Scope};
use crate::{model::Definition, object, Result};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Selection<'a> {
    pub crates: Vec<&'a str>,
    pub modules: Vec<&'a str>,
    pub module_trees: Vec<&'a str>,
    pub files: Vec<&'a str>,
    pub kind: Option<&'a str>,
    pub search: Option<&'a str>,
    pub exclude_macro_only: bool,
}

impl Selection<'_> {
    fn matches_module(&self, body: &Definition) -> bool {
        if self.modules.is_empty() && self.module_trees.is_empty() {
            return true;
        }
        let module = body.module.as_str();
        let within = |path: &str, root: &str| {
            path == root
                || path
                    .strip_prefix(root)
                    .is_some_and(|tail| tail.starts_with("::"))
        };
        let path_for = |selector: &str| {
            if self.crates.is_empty() || within(selector, &body.crate_name) {
                Some(module)
            } else {
                module.split_once("::").map(|(_, relative)| relative)
            }
        };
        self.modules
            .iter()
            .any(|&key| body.module_id == key || path_for(key) == Some(key))
            || self
                .module_trees
                .iter()
                .any(|&root| path_for(root).is_some_and(|path| within(path, root)))
    }

    fn matcher(&self) -> impl Fn(&Definition) -> bool + '_ {
        let search = self.search.map(str::to_lowercase);
        let names: Vec<_> = self.crates.iter().map(|s| s.replace('-', "_")).collect();
        move |body: &Definition| {
            (self.crates.is_empty()
                || self.crates.contains(&body.crate_id.as_str())
                || self.crates.contains(&body.crate_name.as_str())
                || names.contains(&body.crate_name))
                && self.matches_module(body)
                && (self.files.is_empty() || self.files.contains(&body.site.file.as_str()))
                && self.kind.is_none_or(|s| s == body.kind)
                && search
                    .as_ref()
                    .is_none_or(|q| body.name.to_lowercase().contains(q))
                && !(self.exclude_macro_only && body.macro_only())
        }
    }
}

impl<'a> QueryEngine<'a> {
    pub fn select(&self, filter: &Selection) -> Vec<&'a Definition> {
        let report = self.workspace.report();
        let matches = filter.matcher();
        report.bodies.iter().filter(|body| matches(body)).collect()
    }

    pub fn resolve(
        &self,
        filter: &Selection,
        id: Option<&str>,
        symbol: Option<&str>,
    ) -> Result<&'a Definition> {
        self.workspace.resolve_where(id, symbol, filter.matcher())
    }

    pub fn scopes(&self, filter: &Selection, by: Scope) -> Rows {
        let mut counts = BTreeMap::new();
        for body in self.select(filter) {
            let (id, name) = by.group(body);
            *counts.entry((name, id)).or_insert(0_usize) += 1;
        }
        Rows {
            metadata: object!("by"=>by.label()),
            results: counts
                .into_iter()
                .map(|((name, id), count)| object!("name"=>name, "id"=>id, "definitions"=>count))
                .collect(),
        }
    }
}
