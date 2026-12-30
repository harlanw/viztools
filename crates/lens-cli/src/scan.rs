use crate::{
    args::Arguments,
    files::{self, Scratch},
};
use lens_core::{
    analysis::Workspace, model::Report, object, storage::ReportBuilder, Error, Result, Value,
};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

const TOOLCHAIN: &str = "nightly-2025-03-01";

fn output(command: &mut Command) -> Result<String> {
    let result = command.stderr(Stdio::inherit()).output()?;
    if !result.status.success() {
        return Err(Error::new(
            "scan_failed",
            format!("{:?} failed: {}", command.get_program(), result.status),
        ));
    }
    Ok(String::from_utf8_lossy(&result.stdout).trim().into())
}

struct Toolchain {
    sysroot: PathBuf,
    compiler: PathBuf,
    host: String,
    commit: Option<String>,
}

impl Toolchain {
    fn find() -> Result<Self> {
        let sysroot = match env::var_os("LENS_SYSROOT") {
            Some(path) => PathBuf::from(path).canonicalize()?,
            None => PathBuf::from(output(
                Command::new("rustup").args(["run", TOOLCHAIN, "rustc", "--print", "sysroot"]),
            )?),
        };
        let compiler = sysroot.join("bin/rustc");
        let version = output(Command::new(&compiler).arg("-vV"))?;
        let field = |prefix| {
            version
                .lines()
                .find_map(|line| line.strip_prefix(prefix))
                .map(String::from)
        };
        let host = field("host: ").ok_or_else(|| Error::new("scan_failed", "No rustc host"))?;
        Ok(Self {
            sysroot,
            compiler,
            host,
            commit: field("commit-hash: "),
        })
    }

    fn cargo(&self) -> Command {
        let mut command = Command::new(self.sysroot.join("bin/cargo"));
        command
            .env("RUSTC", &self.compiler)
            .env("LENS_SYSROOT", &self.sysroot);
        command
    }

    fn wrapper(&self) -> Result<PathBuf> {
        if let Some(path) = env::var_os("LENS_COMPILER") {
            return Ok(fs::canonicalize(path)?);
        }
        let sibling = env::current_exe()?.with_file_name("lens-compiler");
        if sibling.is_file() {
            return Ok(sibling);
        }

        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lens-compiler/Cargo.toml");
        if !manifest.is_file() {
            return Err(Error::new(
                "scan_failed",
                "Install lens-compiler next to lens or set LENS_COMPILER",
            ));
        }
        let adapter = manifest.canonicalize()?;
        let compiler_dir = adapter.parent().unwrap();
        let target = compiler_dir.join("../../target");
        let status = self
            .cargo()
            .current_dir(compiler_dir)
            .arg("build")
            .args(["--offline", "--locked", "--manifest-path"])
            .arg(&adapter)
            .arg("--target-dir")
            .arg(&target)
            .stdout(std::io::stderr())
            .status()?;
        if !status.success() {
            return Err(Error::new(
                "scan_failed",
                "Build lens-compiler with rustc-dev and llvm-tools",
            ));
        }
        Ok(target.join("debug/lens-compiler").canonicalize()?)
    }

    fn library_path(&self) -> Result<OsString> {
        let dirs = [
            self.sysroot.join("lib"),
            self.sysroot
                .join("lib/rustlib")
                .join(&self.host)
                .join("lib"),
        ];
        let old = env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
        env::join_paths(
            dirs.into_iter()
                .chain(env::split_paths(&old).filter(|p| !p.as_os_str().is_empty())),
        )
        .map_err(|e| Error::new("scan_failed", e.to_string()))
    }
}

pub struct Scan {
    pub raw: Value,
    pub workspace: Workspace,
}

pub struct ScanPlan {
    root: PathBuf,
    flags: Vec<String>,
    binary: Option<PathBuf>,
    profile: String,
}

impl ScanPlan {
    pub fn new(args: &Arguments) -> Result<Self> {
        let root = Path::new(args.path.as_deref().unwrap_or("."));
        if !root.join("Cargo.toml").is_file() {
            return Err(Error::new(
                "not_found",
                format!("No Cargo.toml in {}", root.display()),
            ));
        }
        let root = root.canonicalize()?;
        let mut flags = vec![];
        if let Some(package) = args.get("package") {
            flags.extend(["--package".into(), package.into()]);
        } else if !args.passthrough {
            flags.push("--workspace".into());
        }
        for flag in [
            "locked",
            "offline",
            "release",
            "no-default-features",
            "all-features",
        ] {
            if args.has(flag) {
                flags.push(format!("--{flag}"));
            }
        }
        for name in ["bin", "features"] {
            if let Some(value) = args.get(name) {
                flags.extend([format!("--{name}"), value.into()]);
            }
        }
        flags.extend(args.cargo_args.iter().cloned());
        let mut profile = "dev".to_owned();
        for (index, flag) in flags.iter().enumerate() {
            if flag == "--target-dir" || flag.starts_with("--target-dir=") {
                return Err(Error::request(
                    "lens controls the temporary target directory",
                ));
            }
            if flag == "--release" || flag == "-r" {
                profile = "release".into();
            }
            if let Some(p) = flag.strip_prefix("--profile=") {
                profile = p.into();
            }
            if flag == "--profile" {
                if let Some(p) = flags.get(index + 1) {
                    profile = p.clone();
                }
            }
        }
        let binary = args.get("binary").map(PathBuf::from);
        if binary.as_ref().is_some_and(|p| {
            p.file_name().is_none()
                || p.components().any(|c| {
                    matches!(
                        c,
                        Component::ParentDir | Component::RootDir | Component::Prefix(_)
                    )
                })
        }) {
            return Err(Error::request(
                "--binary must name a file under Cargo's target directory",
            ));
        }
        Ok(Self {
            root,
            flags,
            binary,
            profile,
        })
    }

    pub fn output_dir(&self) -> PathBuf {
        self.root.join("target/lens")
    }

    pub fn execute(&self) -> Result<Scan> {
        let tools = Toolchain::find()?;
        let temp = Scratch::new()?;
        let records = temp.0.join("records");
        let target = temp.0.join("target");
        fs::create_dir(&records)?;
        let status = tools
            .cargo()
            .current_dir(&self.root)
            .env("RUSTC_WORKSPACE_WRAPPER", tools.wrapper()?)
            .env("LD_LIBRARY_PATH", tools.library_path()?)
            .env("LENS_DIR", &records)
            .env("CARGO_TARGET_DIR", &target)
            .env("CARGO_INCREMENTAL", "0")
            .arg("build")
            .args(&self.flags)
            .stdout(std::io::stderr())
            .status()?;
        if !status.success() {
            let mut err = Error::new(
                "scan_failed",
                "Cargo build failed. See compiler diagnostics on stderr.",
            );
            err.details.set("status", status.code().map(|n| n as u64));
            return Err(err);
        }

        let mut merger = ReportBuilder::default();
        let mut paths = fs::read_dir(&records)?
            .map(|e| e.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for path in paths {
            if path.extension().is_some_and(|e| e == "json") {
                merger.add(&Value::parse(&fs::read_to_string(path)?)?, &self.root)?;
            }
        }
        if let Some(binary) = &self.binary {
            let listing = output(
                Command::new("nm")
                    .args(["-S", "--defined-only"])
                    .arg(target.join(binary)),
            )?;
            merger.symbols(&listing);
        }
        let revision = Command::new("git")
            .current_dir(&self.root)
            .args(["rev-parse", "--verify", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
        let metadata = object!("host"=>tools.host, "commit"=>tools.commit, "profile"=>&self.profile,
                               "revision"=>revision);
        let binary = self.binary.as_ref().and_then(|b| b.file_name()?.to_str());
        let raw = merger.finish(TOOLCHAIN, binary, metadata)?;
        let workspace = Workspace::new(Report::decode(&raw)?)?;
        Ok(Scan { raw, workspace })
    }
}

pub struct ReportOutput(PathBuf);

impl ReportOutput {
    pub fn new(dest: impl AsRef<Path>) -> Result<Self> {
        let path = std::path::absolute(dest)?;
        if path.is_symlink()
            || (path.try_exists()? && (!path.is_file() || Report::load(&path).is_err()))
        {
            return Err(Error::new(
                "invalid_output",
                format!(
                    "Refusing to replace {}. Choose a new path or an existing Lens report",
                    path.display()
                ),
            ));
        }
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn save(&self, raw: &Value) -> Result<()> {
        files::publish(&self.0, raw.to_string().as_bytes())
    }
}

pub fn run(args: &Arguments) -> Result<Value> {
    let plan = ScanPlan::new(args)?;
    let dest = args.get("output").unwrap_or("report.lens");
    if dest == "-" {
        return Ok(plan.execute()?.raw);
    }
    let output = ReportOutput::new(dest)?;
    let scan = plan.execute()?;
    output.save(&scan.raw)?;
    let report = scan.raw;
    Ok(
        object!("output"=>output.path().to_string_lossy().as_ref(), "report_format"=>&report["format"],
               "definitions"=>report.rows("bodies")?.len(), "binary"=>&report["binary"]),
    )
}
