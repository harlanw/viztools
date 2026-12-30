use std::{env, process::Command};

fn main() {
    let rustc = env::var_os("RUSTC").expect("Cargo sets RUSTC");
    let out = Command::new(rustc)
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    assert!(out.status.success(), "failed to locate the rustc sysroot");
    let root = String::from_utf8(out.stdout).unwrap();
    println!("cargo:rustc-link-search=native={}/lib", root.trim());
    println!("cargo:rerun-if-changed=build.rs");
}
