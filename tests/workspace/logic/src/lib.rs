#![allow(dead_code)]
use std::sync::atomic::{AtomicUsize, Ordering};

mod other;
mod inline {
    pub fn nearby() {}
}
fn local() {}
pub fn locations() {
    local();
    local();
    inline::nearby();
    other::remote();
}

pub trait Sound {
    fn speak(&self);
}
pub struct Bell;
impl Sound for Bell {
    fn speak(&self) {}
}
pub fn dispatch(x: &dyn Sound, p: fn()) {
    Bell.speak();
    local();
    x.speak();
    p();
}
pub fn generic<T: Sound>(x: T) {
    x.speak();
}
pub fn flow(x: u8) -> u8 {
    if x > 1 {
        match x {
            2 => 42,
            _ => 24,
        }
    } else {
        0
    }
}
pub fn loops(x: u8) {
    for _ in 0..x {
        loop {
            if x > 1 {
                local();
            }
            break;
        }
    }
}
pub fn single_while(mut x: u8) {
    while x > 0 {
        x -= 1;
    }
}
static mut VALUE: u64 = 1;
static COUNT: AtomicUsize = AtomicUsize::new(0);
pub fn globals() -> u64 {
    COUNT.fetch_add(1, Ordering::Relaxed);
    unsafe {
        VALUE = 3;
        VALUE += 1;
        VALUE
    }
}
pub fn buffer(src: &[u8; 4096]) -> [u8; 4096] {
    *src
}
pub fn duplicate<T: Copy>(x: &T) -> T {
    *x
}
pub fn bulk(a: &mut [u8], b: &[u8]) {
    a.copy_from_slice(b);
}
pub unsafe fn raw(a: *const u16, b: *mut u16) {
    std::ptr::copy_nonoverlapping(a, b, 8);
}
pub fn memory() {
    let _v = Box::new(4_u32);
}
pub unsafe fn allocator(l: std::alloc::Layout) {
    let p = std::alloc::alloc(l);
    if !p.is_null() {
        std::alloc::dealloc(p, l);
    }
}
extern "C" {
    fn getpid() -> i32;
}
pub fn system() -> i32 {
    unsafe { getpid() }
}
pub fn getpid_like() -> i32 {
    fn getpid() -> i32 {
        123
    }
    getpid()
}
pub fn alloc() {}
pub fn tasks() {
    let _ = std::thread::spawn(|| local()).join();
}
pub async fn waiting() {
    async {
        local();
    }
    .await;
}

pub struct Row {
    pub id: String,
}
pub struct Count {
    pub id: u32,
}
pub struct Imitator;
impl Imitator {
    pub fn clone(&self) -> Self {
        Self
    }
}
pub enum Pair {
    A { id: u32 },
    B { id: u32 },
}
pub fn first() -> Pair {
    Pair::A { id: 0 }
}
pub fn second() -> Pair {
    Pair::B { id: 0 }
}
pub fn read(r: &Row) -> String {
    r.id.clone()
}
pub fn number(c: &Count) -> u32 {
    Clone::clone(&c.id)
}
pub fn fake() {
    Imitator.clone();
}
macro_rules! inner {
    ($e:expr) => {
        format!("{}", $e)
    };
}
macro_rules! outer {
    ($e:expr) => {
        inner!($e)
    };
}
#[inline(never)]
pub fn render<T: std::fmt::Display>(value: T) -> String {
    outer!(value)
}

pub fn root(n: u8) {
    left(n);
    right(n);
    left(n);
}
fn left(n: u8) {
    leaf(n);
}
fn right(n: u8) {
    leaf(n);
}
fn leaf(n: u8) {
    if n > 1 {
        root(n - 1);
    }
}

#[derive(Clone)]
pub struct Auto {
    pub key: u64,
    pub payload: String,
}
pub fn inside() -> u32 {
    let f = || number(&Count { id: 1 });
    f()
}
pub fn calls_fn(f: impl Fn(i32) -> i32) -> i32 {
    f(123)
}
pub fn calls_dyn(f: &dyn Fn(i32) -> i32) -> i32 {
    f(123)
}
pub fn helper<T: Copy>(x: &T) -> (T, u64) {
    (*x, unsafe { VALUE })
}
pub fn read_only() -> usize {
    COUNT.load(Ordering::Acquire)
}
pub fn write_only() {
    COUNT.store(1, Ordering::Release)
}
pub fn vecs(n: usize) -> Vec<u32> {
    let mut data = Vec::with_capacity(n);
    data.push(42);
    data
}
pub const fn sum(x: i32) -> i32 {
    x + 1
}
pub const SUM: i32 = sum(41);
pub fn nested() -> i32 {
    const { sum(99) }
}
pub fn system_via() -> i32 {
    system()
}
pub fn branch_sibling(x: bool, y: bool) -> bool {
    if x {
        return y;
    }
    if y {
        return x;
    }
    false
}
