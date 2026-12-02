//! Shared key table (json_engine.c section 2): member names interned once per
//! module as 32-bit ids, reference counted.
//!
//! Slots live in segments that double in size and never move, so a background
//! thread (lazy free, forkless save) can go from an id to the key bytes while
//! the main thread interns other keys. The hash index, the free list and the
//! slot contents are written by the main thread only. Other threads only
//! decrement counts. A count that reaches zero on the main thread frees the
//! slot at once; one that reaches zero elsewhere leaves the slot live at zero
//! and sets DIRTY, and the next intern miss on the main thread sweeps.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

const SEG0_BITS: u32 = 6;
const SEG0: usize = 1 << SEG0_BITS;
const MAX_SEGS: usize = 26;
const FREE: usize = usize::MAX;

pub struct KeyInfo {
    pub name: Box<[u8]>,
    /// `"name":` as the writer emits it (quoted, escaped).
    pub ser: Box<[u8]>,
    pub hash: u32,
    pub noesc: bool,
}

struct Slot {
    cnt: AtomicUsize,
    info: UnsafeCell<Option<KeyInfo>>,
}

struct Table {
    segs: [AtomicPtr<Slot>; MAX_SEGS],
    nseg: UnsafeCell<usize>,
    ht: UnsafeCell<Vec<u32>>, // open addressing over ids, 0 = empty, TOMB = deleted
    ht_used: UnsafeCell<usize>, // live + tombstones
    ht_live: UnsafeCell<usize>,
    free_ids: UnsafeCell<Vec<u32>>,
    next_id: UnsafeCell<u32>,
    live_bytes: AtomicUsize,
    total_bytes: AtomicUsize,
}
unsafe impl Sync for Table {}

const TOMB: u32 = u32::MAX;
#[allow(clippy::declare_interior_mutable_const)]
const NULL_SEG: AtomicPtr<Slot> = AtomicPtr::new(std::ptr::null_mut());

static T: Table = Table {
    segs: [NULL_SEG; MAX_SEGS],
    nseg: UnsafeCell::new(0),
    ht: UnsafeCell::new(Vec::new()),
    ht_used: UnsafeCell::new(0),
    ht_live: UnsafeCell::new(0),
    free_ids: UnsafeCell::new(Vec::new()),
    next_id: UnsafeCell::new(1),
    live_bytes: AtomicUsize::new(0),
    total_bytes: AtomicUsize::new(0),
};
static DIRTY: AtomicBool = AtomicBool::new(false);
static MAIN_THREAD: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn thread_token() -> usize {
    thread_local! { static TOK: u8 = const { 0 }; }
    TOK.with(|t| t as *const u8 as usize)
}

/// Records the calling thread as the main thread. Call once at load.
pub fn set_main_thread() {
    MAIN_THREAD.store(thread_token(), Ordering::Relaxed);
}

#[inline]
pub fn on_main() -> bool {
    MAIN_THREAD.load(Ordering::Relaxed) == thread_token()
}

#[inline]
fn locate(id: u32) -> (usize, usize) {
    let i = (id - 1) as usize;
    let seg = (usize::BITS - 1 - ((i >> SEG0_BITS) + 1).leading_zeros()) as usize;
    let base = SEG0 * ((1usize << seg) - 1);
    (seg, i - base)
}

#[inline]
fn slot(id: u32) -> &'static Slot {
    let (s, i) = locate(id);
    unsafe { &*T.segs[s].load(Ordering::Acquire).add(i) }
}

#[inline]
fn hash_bytes(b: &[u8]) -> u32 {
    // wyhash-style fold: fast for the short names that dominate.
    let mut h: u64 = 0x9E37_79B9_7F4A_7C15 ^ (b.len() as u64);
    let mut chunks = b.chunks_exact(8);
    for c in &mut chunks {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        h ^= h >> 32;
    }
    let r = chunks.remainder();
    if !r.is_empty() {
        let mut t = [0u8; 8];
        t[..r.len()].copy_from_slice(r);
        h = (h ^ u64::from_le_bytes(t)).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
        h ^= h >> 29;
    }
    (h ^ (h >> 32)) as u32
}

fn make_ser(name: &[u8], noesc: bool) -> Box<[u8]> {
    let mut v = Vec::with_capacity(name.len() + 3);
    v.push(b'"');
    if noesc {
        v.extend_from_slice(name);
    } else {
        crate::read::escape_into(name, &mut v);
    }
    v.extend_from_slice(b"\":");
    v.into_boxed_slice()
}

#[inline]
fn info(id: u32) -> &'static KeyInfo {
    unsafe { (*slot(id).info.get()).as_ref().unwrap_unchecked() }
}

/// The decoded bytes of a key. Valid while the caller holds a reference.
#[inline]
pub fn name(id: u32) -> &'static [u8] {
    &info(id).name
}

/// `"name":` ready to append.
#[inline]
pub fn ser(id: u32) -> &'static [u8] {
    &info(id).ser
}

#[inline]
pub fn incr(id: u32) {
    slot(id).cnt.fetch_add(1, Ordering::Relaxed);
}

/// Drops one reference. `main` says the caller is the main thread.
#[inline]
pub fn decr(id: u32, main: bool) {
    let s = slot(id);
    if s.cnt.fetch_sub(1, Ordering::AcqRel) == 1 {
        let inf = info(id);
        T.live_bytes.fetch_sub(inf.name.len() + inf.ser.len(), Ordering::Relaxed);
        if main {
            unsafe { free_slot(id) };
        } else {
            DIRTY.store(true, Ordering::Release);
        }
    }
}

unsafe fn ht_remove(id: u32, hash: u32) {
    let ht = &mut *T.ht.get();
    let mask = ht.len() - 1;
    let mut x = hash as usize & mask;
    loop {
        let e = ht[x];
        if e == id {
            ht[x] = TOMB;
            *T.ht_live.get() -= 1;
            return;
        }
        if e == 0 {
            return;
        }
        x = (x + 1) & mask;
    }
}

unsafe fn free_slot(id: u32) {
    let s = slot(id);
    let inf = (*s.info.get()).take().unwrap();
    ht_remove(id, inf.hash);
    T.total_bytes.fetch_sub(inf.name.len() + inf.ser.len() + 64, Ordering::Relaxed);
    s.cnt.store(FREE, Ordering::Release);
    (*T.free_ids.get()).push(id);
}

/// Frees slots whose last reference was dropped off the main thread.
pub fn sweep() {
    if !DIRTY.swap(false, Ordering::AcqRel) {
        return;
    }
    let next = unsafe { *T.next_id.get() };
    for id in 1..next {
        let s = slot(id);
        if s.cnt.load(Ordering::Acquire) == 0 {
            unsafe { free_slot(id) };
        }
    }
}

unsafe fn ht_grow() {
    let ht = &mut *T.ht.get();
    let ncap = if ht.is_empty() { 1024 } else if *T.ht_live.get() * 2 > ht.len() { ht.len() * 2 } else { ht.len() };
    let mut nh = vec![0u32; ncap];
    let mask = ncap - 1;
    for &e in ht.iter() {
        if e != 0 && e != TOMB {
            let mut x = info(e).hash as usize & mask;
            while nh[x] != 0 {
                x = (x + 1) & mask;
            }
            nh[x] = e;
        }
    }
    *T.ht_used.get() = *T.ht_live.get();
    *ht = nh;
}

fn ensure_seg(s: usize) {
    if T.segs[s].load(Ordering::Acquire).is_null() {
        let n = SEG0 << s;
        let mut v: Vec<Slot> = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(Slot { cnt: AtomicUsize::new(FREE), info: UnsafeCell::new(None) });
        }
        let p = Box::into_raw(v.into_boxed_slice()) as *mut Slot;
        T.segs[s].store(p, Ordering::Release);
        unsafe { *T.nseg.get() = s + 1 };
    }
}

fn find_in_ht(name: &[u8], hash: u32) -> Option<u32> {
    unsafe {
        let ht = &*T.ht.get();
        if ht.is_empty() {
            return None;
        }
        let mask = ht.len() - 1;
        let mut x = hash as usize & mask;
        loop {
            let e = ht[x];
            if e == 0 {
                return None;
            }
            if e != TOMB {
                let inf = info(e);
                if inf.hash == hash && &*inf.name == name {
                    return Some(e);
                }
            }
            x = (x + 1) & mask;
        }
    }
}

/// Whether `id` is a key whose name is `name`. Main thread only. Used to
/// confirm a predicted key before the hash lookup.
#[inline]
pub fn name_is(id: u32, name: &[u8]) -> bool {
    unsafe {
        if id == 0 || id >= *T.next_id.get() {
            return false;
        }
        let s = slot(id);
        if s.cnt.load(Ordering::Relaxed) == FREE {
            return false;
        }
        match &*s.info.get() {
            Some(inf) => &*inf.name == name,
            None => false,
        }
    }
}

/// One more reference on a key found by `name_is`. Like the hit path of
/// `intern`, it revives a key whose count had reached zero.
#[inline]
pub fn incr_found(id: u32) {
    if slot(id).cnt.fetch_add(1, Ordering::Relaxed) == 0 {
        T.live_bytes.fetch_add(info(id).name.len() + info(id).ser.len(), Ordering::Relaxed);
    }
}

/// Looks a name up without creating it. Does not take a reference.
pub fn find(name: &[u8]) -> Option<u32> {
    find_in_ht(name, hash_bytes(name))
}

/// Interns a member name and takes one reference on it. Main thread only.
pub fn intern(name: &[u8], noesc: bool) -> u32 {
    let hash = hash_bytes(name);
    if let Some(id) = find_in_ht(name, hash) {
        let s = slot(id);
        if s.cnt.fetch_add(1, Ordering::Relaxed) == 0 {
            // revived from a pending sweep
            T.live_bytes.fetch_add(info(id).name.len() + info(id).ser.len(), Ordering::Relaxed);
        }
        return id;
    }
    if DIRTY.load(Ordering::Acquire) {
        sweep();
    }
    unsafe {
        let id = match (*T.free_ids.get()).pop() {
            Some(id) => id,
            None => {
                let id = *T.next_id.get();
                *T.next_id.get() = id + 1;
                ensure_seg(locate(id).0);
                id
            }
        };
        let ser = make_ser(name, noesc);
        let inf = KeyInfo { name: name.to_vec().into_boxed_slice(), ser, hash, noesc };
        let sz = inf.name.len() + inf.ser.len();
        T.live_bytes.fetch_add(sz, Ordering::Relaxed);
        T.total_bytes.fetch_add(sz + 64, Ordering::Relaxed);
        let s = slot(id);
        *s.info.get() = Some(inf);
        s.cnt.store(1, Ordering::Release);
        let ht = &*T.ht.get();
        if ht.is_empty() || (*T.ht_used.get() + 1) * 4 > ht.len() * 3 {
            ht_grow();
        }
        let ht = &mut *T.ht.get();
        let mask = ht.len() - 1;
        let mut x = hash as usize & mask;
        while ht[x] != 0 && ht[x] != TOMB {
            x = (x + 1) & mask;
        }
        if ht[x] == 0 {
            *T.ht_used.get() += 1;
        }
        ht[x] = id;
        *T.ht_live.get() += 1;
        id
    }
}

/// (keys with a live slot, bytes of the table, bytes of names referenced now)
pub fn stats() -> (usize, usize, usize) {
    (unsafe { *T.ht_live.get() }, T.total_bytes.load(Ordering::Relaxed), T.live_bytes.load(Ordering::Relaxed))
}

/// Number of keys still referenced (for tests).
pub fn referenced() -> usize {
    let next = unsafe { *T.next_id.get() };
    (1..next).filter(|&id| {
        let c = slot(id).cnt.load(Ordering::Acquire);
        c != FREE && c != 0
    })
    .count()
}

#[inline]
pub fn noesc(id: u32) -> bool {
    info(id).noesc
}
