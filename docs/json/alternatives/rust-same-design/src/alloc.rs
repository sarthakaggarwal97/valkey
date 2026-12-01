//! Node allocation. Every node comes from the server allocator (so it is
//! counted in used_memory and `usable` is the allocator's own size class) and
//! is 8-byte aligned, which the spine word tags rely on. Allocation and free
//! add to a per-thread (bytes, nodes) accumulator that the engine reads to
//! keep the O(1) document totals.

use std::cell::Cell;

#[cfg(feature = "system-alloc")]
mod sys {
    pub unsafe fn alloc(n: usize) -> *mut u8 {
        libc::malloc(n) as *mut u8
    }
    pub unsafe fn realloc(p: *mut u8, n: usize) -> *mut u8 {
        libc::realloc(p as *mut libc::c_void, n) as *mut u8
    }
    pub unsafe fn free(p: *mut u8) {
        libc::free(p as *mut libc::c_void)
    }
    pub unsafe fn usable(p: *mut u8) -> usize {
        libc::malloc_usable_size(p as *mut libc::c_void)
    }
}

#[cfg(not(feature = "system-alloc"))]
mod sys {
    use valkey_module::raw;
    pub unsafe fn alloc(n: usize) -> *mut u8 {
        raw::RedisModule_Alloc.unwrap()(n) as *mut u8
    }
    pub unsafe fn realloc(p: *mut u8, n: usize) -> *mut u8 {
        raw::RedisModule_Realloc.unwrap()(p as *mut std::os::raw::c_void, n) as *mut u8
    }
    pub unsafe fn free(p: *mut u8) {
        raw::RedisModule_Free.unwrap()(p as *mut std::os::raw::c_void)
    }
    pub unsafe fn usable(p: *mut u8) -> usize {
        raw::RedisModule_MallocUsableSize.unwrap()(p as *mut std::os::raw::c_void)
    }
}

thread_local! {
    static ACCT: Cell<(i64, i64)> = const { Cell::new((0, 0)) };
}

#[inline]
fn acct(bytes: i64, nodes: i64) {
    ACCT.with(|a| {
        let (b, n) = a.get();
        a.set((b + bytes, n + nodes));
    });
}

/// Zeroes the accumulator and returns nothing; pair with `take_acct`.
pub fn reset_acct() {
    ACCT.with(|a| a.set((0, 0)));
}

/// (bytes, nodes) allocated minus freed since `reset_acct`.
pub fn take_acct() -> (i64, i64) {
    ACCT.with(|a| a.get())
}

pub fn set_acct(v: (i64, i64)) {
    ACCT.with(|a| a.set(v));
}

/// Allocates a node of `n` bytes and counts it.
#[inline]
pub unsafe fn node_alloc(n: usize) -> *mut u8 {
    let p = sys::alloc(n);
    debug_assert!(p as usize & 7 == 0);
    acct(sys::usable(p) as i64, 1);
    p
}

/// Grows or shrinks a node, keeping the accounting right.
pub unsafe fn node_realloc(p: *mut u8, n: usize) -> *mut u8 {
    let old = sys::usable(p);
    let q = sys::realloc(p, n);
    acct(sys::usable(q) as i64 - old as i64, 0);
    q
}

/// Frees a node and counts it.
#[inline]
pub unsafe fn node_free(p: *mut u8) {
    acct(-(sys::usable(p) as i64), -1);
    sys::free(p);
}

/// Frees without touching the accumulator (bulk frees, other threads).
#[inline]
pub unsafe fn node_free_raw(p: *mut u8) {
    sys::free(p);
}

#[inline]
pub unsafe fn usable(p: *mut u8) -> usize {
    sys::usable(p)
}
