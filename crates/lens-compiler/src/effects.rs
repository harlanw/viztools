use rustc_hir::def::DefKind;
use rustc_middle::ty::{self, TyCtxt};
use rustc_span::{def_id::DefId, Symbol};

pub struct Api {
    pub owner: String,
    pub name: String,
    pub path: String,
    pub krate: Symbol,
    pub module: Option<Symbol>,
    foreign: bool,
}

impl Api {
    pub fn new(tcx: TyCtxt<'_>, id: DefId) -> Self {
        let mut root_item = id;
        while let Some(parent) = tcx.opt_parent(root_item) {
            if parent.is_crate_root() {
                break;
            }
            root_item = parent;
        }
        let module = (tcx.def_kind(root_item) == DefKind::Mod).then(|| tcx.item_name(root_item));
        let owner = tcx
            .impl_of_method(id)
            .and_then(|imp| match tcx.type_of(imp).instantiate_identity().kind() {
                ty::Adt(def, _) => Some(tcx.item_name(def.did()).to_string()),
                ty::Slice(_) => Some("slice".into()),
                _ => None,
            })
            .or_else(|| tcx.trait_of_item(id).map(|t| tcx.item_name(t).to_string()))
            .unwrap_or_default();
        let foreign = matches!(tcx.def_kind(id), DefKind::Fn) && tcx.is_foreign_item(id);
        let mut name = tcx
            .opt_item_name(id)
            .map(|n| n.to_string())
            .unwrap_or_default();
        if foreign {
            if let Some(link) = tcx.codegen_fn_attrs(id).link_name {
                name = link.to_string();
            }
        }
        Self {
            owner,
            name,
            krate: tcx.crate_name(id.krate),
            module,
            foreign,
            path: tcx.def_path_str(id),
        }
    }

    pub fn atomic(&self) -> bool {
        matches!(self.krate.as_str(), "core" | "std")
            && self.module.is_some_and(|m| m.as_str() == "sync")
            && self.owner.starts_with("Atomic")
    }

    pub fn effect(&self) -> Option<&'static str> {
        let name = self.name.as_str();
        if self.foreign {
            return match name {
                "malloc" | "calloc" | "aligned_alloc" => Some("allocate"),
                "realloc" => Some("reallocate"),
                "syscall" | "read" | "write" | "readv" | "writev" | "open" | "openat" | "close"
                | "fsync" | "lseek" | "mmap" | "munmap" | "mprotect" | "ioctl" | "socket"
                | "connect" | "accept" | "sendto" | "recvfrom" | "poll" | "select" | "fork"
                | "execve" | "getpid" | "futex" => Some("syscall-wrapper"),
                _ => None,
            };
        }
        if !matches!(self.krate.as_str(), "std" | "core" | "alloc") {
            return None;
        }
        match (self.owner.as_str(), name) {
            ("Box" | "Rc" | "Arc", "new" | "pin" | "new_uninit" | "new_zeroed") => Some("allocate"),
            ("Vec" | "String" | "HashMap" | "HashSet" | "VecDeque", "with_capacity")
            | (
                "Vec" | "String" | "VecDeque",
                "push" | "push_str" | "push_back" | "reserve" | "reserve_exact"
                | "extend_from_slice" | "resize",
            )
            | ("slice", "to_vec")
            | ("", "from_elem")
                if self.path.contains("::vec")
                    || self.path.contains("::string")
                    || self.path.contains("::slice")
                    || self.path.contains("::collections") =>
            {
                Some("possible-allocation")
            }
            (_, "alloc" | "alloc_zeroed") if self.path.contains("::alloc::") => Some("allocate"),
            (_, "realloc") if self.path.contains("::alloc::") => Some("reallocate"),
            (
                _,
                "read" | "write" | "open" | "create" | "read_to_string" | "remove_file"
                | "metadata",
            ) if self.path.contains("::fs::") => Some("possible-io"),
            _ => None,
        }
    }

    pub fn atomic_access(&self) -> Option<(bool, bool)> {
        if !self.atomic() {
            return None;
        }
        match self.name.as_str() {
            "load" => Some((true, false)),
            "store" => Some((false, true)),
            "swap" | "compare_exchange" | "compare_exchange_weak" | "compare_and_swap" => {
                Some((true, true))
            }
            name if name.starts_with("fetch_") => Some((true, true)),
            _ => None,
        }
    }
}
