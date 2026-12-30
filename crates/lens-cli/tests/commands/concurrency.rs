use super::{ok, Temp};
use std::fs;

#[test]
#[ignore = "requires the pinned nightly with rustc-dev and llvm-tools"]
fn concurrency_sites_follow_definitions_and_future_proofs() {
    let dir = Temp::new("concurrency");
    let mut manifest = String::from(
        r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"
[lib]
path = "lib.rs"
[dependencies]
"#,
    );
    for (alias, name, source) in [
        (
            "rt",
            "tokio",
            r#"
pub mod task {
    pub fn spawn(_: impl std::future::Future) -> std::future::Ready<()> {
        std::future::ready(())
    }
    pub fn spawn_blocking(_: impl FnOnce()) {}
}
pub use task::spawn;
pub mod sync {
    pub struct Mutex;
    impl Mutex { pub async fn lock(&self) {} }
    pub struct Notify;
    impl Notify { pub fn notify_one(&self) {} }
}
pub mod unrelated { pub fn spawn() {} }
#[macro_export]
macro_rules! join {
    ($a:expr, $b:expr) => {{
        std::future::ready(()).await;
        ($a.await, $b.await)
    }}
}
"#,
        ),
        ("pool", "rayon_core", "pub fn join() {}"),
        (
            "parallel",
            "rayon",
            r#"
pub trait IntoParallelRefIterator { fn par_iter(&self) {} }
impl IntoParallelRefIterator for u32 {}
"#,
        ),
        ("executor", "futures_executor", "pub fn block_on() {}"),
        (
            "queue",
            "crossbeam_channel",
            "pub struct Sender; impl Sender { pub fn try_send(&self) {} }",
        ),
        (
            "parking",
            "lock_api",
            "pub struct RwLock; impl RwLock { pub fn read(&self) {} }",
        ),
    ] {
        fs::create_dir(dir.file(name)).unwrap();
        fs::write(dir.file(&format!("{name}/Cargo.toml")), format!(
            "[package]\nname = '{name}'\nversion = '0.1.0'\nedition = '2021'\n[lib]\npath = 'lib.rs'\n"
        )).unwrap();
        fs::write(dir.file(&format!("{name}/lib.rs")), source).unwrap();
        manifest.push_str(&format!(
            "{alias} = {{ package = '{name}', path = '{name}' }}\n"
        ));
    }
    fs::write(dir.file("Cargo.toml"), manifest).unwrap();
    fs::write(
        dir.file("lib.rs"),
        r#"
use rt::{join as together, spawn as launch};
use std::future::{ready, Future, Ready};

async fn work() {}
fn factory() -> impl Future<Output = ()> { ready(()) }
pub async fn schedule() {
    launch(work()).await;
    rt::task::spawn_blocking(|| {});
    rt::sync::Mutex.lock().await;
    rt::sync::Notify.notify_one();
}
pub async fn combine() {
    together!(work(), factory());
    together!(work(), factory());
}
pub fn indirect<F: Future>(make: fn() -> F, ptr: fn() -> Ready<()>) {
    drop(make());
    drop(ptr());
}
pub fn other_libraries() {
    use parallel::IntoParallelRefIterator;
    pool::join();
    1u32.par_iter();
    executor::block_on();
    queue::Sender.try_send();
    parking::RwLock.read();
}
pub fn standard() {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let _ = tx.try_send(1);
    let _ = rx.try_recv();
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    std::thread::yield_now();
}
mod tokio { pub fn spawn() {} }
struct Mutex;
impl Mutex { fn lock(&self) {} }
macro_rules! join { () => { () } }
pub fn unrelated<T>(make: fn() -> T) {
    rt::unrelated::spawn();
    tokio::spawn();
    Mutex.lock();
    join!();
    drop(make());
}
"#,
    )
    .unwrap();

    let report = dir.file("scan.lens");
    ok(&["scan", dir.0.to_str().unwrap(), "--offline", "-o", &report]);
    let check = |name: &str, kinds: &[&str]| {
        let result = ok(&[
            "explain",
            &report,
            "--symbol",
            name,
            "--metric",
            "async-threading",
        ]);
        let sites = result.rows("results").unwrap();
        assert_eq!(
            result["measurement"].uint("value").unwrap(),
            kinds.len() as u64,
            "{name}: {result}"
        );
        assert_eq!(
            sites
                .iter()
                .map(|s| s["evidence"].text("kind").unwrap())
                .collect::<Vec<_>>(),
            kinds,
            "{name}"
        );
        for site in sites {
            let evidence = &site["evidence"];
            assert_eq!(evidence.text("file").unwrap(), "lib.rs");
            assert!(evidence.uint("line").unwrap() > 0);
            if !matches!(evidence["kind"].as_str(), Some("async" | "await")) && name != "indirect" {
                assert!(evidence.text("subject").is_ok(), "{evidence}");
            }
        }
    };
    check(
        "schedule",
        &[
            "async",
            "task",
            "future-call",
            "await",
            "task",
            "synchronize",
            "await",
            "synchronize",
        ],
    );
    check(
        "combine",
        &[
            "async",
            "task",
            "future-call",
            "future-call",
            "task",
            "future-call",
            "future-call",
        ],
    );
    check("indirect", &["future-call", "future-call"]);
    check(
        "other_libraries",
        &["thread", "thread", "task", "synchronize", "synchronize"],
    );
    check(
        "standard",
        &[
            "synchronize",
            "synchronize",
            "synchronize",
            "synchronize",
            "thread",
        ],
    );
    check("unrelated", &[]);
}
