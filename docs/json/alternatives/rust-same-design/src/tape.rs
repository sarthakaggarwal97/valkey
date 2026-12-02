//! Tapes (json_engine.c sections 3 and 4): the flat intermediate form every
//! value passes through. The tokeniser and the document walker write one; the
//! emitter reads it and decides, for every container, whether it is one packed
//! node, a typed array or a spine node. There is no tree: a tape is a flat
//! pre-order array plus an arena of string bytes.

use crate::format::*;
use crate::keys;
use crate::num::{self, NumClass};
use std::sync::atomic::{AtomicU32, Ordering};

pub const T_NULL: u8 = 0;
pub const T_FALSE: u8 = 1;
pub const T_TRUE: u8 = 2;
pub const T_INT: u8 = 3;
pub const T_DBL: u8 = 4;
pub const T_STR: u8 = 5;
pub const T_RAW: u8 = 6;
pub const T_DEC: u8 = 7;
pub const T_KEY: u8 = 8;
pub const T_ARR: u8 = 9;
pub const T_OBJ: u8 = 10;

pub const FL_NOESC: u8 = 1; // STR
pub const FL_REF: u8 = 1; // KEY holds one reference
pub const FL_WIDE: u8 = 2; // ARR/OBJ

pub const NOFIT: u64 = 1 << 40;
pub const NOFIT32: u32 = u32::MAX;

pub const KIND_INT: u8 = 1;
pub const KIND_DBL: u8 = 2;
pub const KIND_OTHER: u8 = 4;
pub const KIND_DEC: u8 = 8;
pub const KIND_STR: u8 = 16;
pub const KIND_LIT: u8 = 32;
const SCALE_NONE: u8 = 0;
const SCALE_MIXED: u8 = 0xFF;

pub const CAP_BYTES_DEFAULT: u32 = 4096;
pub const CAP_ENTRIES_DEFAULT: u32 = 128;
static CAP_BYTES: AtomicU32 = AtomicU32::new(CAP_BYTES_DEFAULT);
static CAP_ENTRIES: AtomicU32 = AtomicU32::new(CAP_ENTRIES_DEFAULT);

pub fn caps() -> (u32, u32) {
    (CAP_BYTES.load(Ordering::Relaxed), CAP_ENTRIES.load(Ordering::Relaxed))
}

pub fn set_caps(bytes: u32, entries: u32) {
    CAP_BYTES.store(bytes.min(PK_LEN16_MAX), Ordering::Relaxed);
    CAP_ENTRIES.store(entries.min(PK_LEN16_MAX), Ordering::Relaxed);
}

/// One tape entry (16 bytes).
///  - INT: b = value. DBL: b = IEEE bits. DEC: b = M, sc = scale.
///  - STR/RAW: a = length, b = arena offset, fl & NOESC.
///  - KEY: a = key id, fl & REF.
///  - ARR/OBJ: a = count, ek = typed kind, sc = decimal scale,
///    b = span (entries of the whole subtree) << 32 | packed size or NOFIT32.
#[derive(Clone, Copy, Default)]
pub struct T {
    pub ty: u8,
    pub fl: u8,
    pub ek: u8,
    pub sc: u8,
    pub a: u32,
    pub b: u64,
}

impl T {
    #[inline]
    pub fn span_of(&self) -> usize {
        if self.ty >= T_ARR {
            (self.b >> 32) as usize
        } else {
            1
        }
    }
    #[inline]
    pub fn fits(&self) -> bool {
        self.b as u32 != NOFIT32
    }
    #[inline]
    pub fn psize(&self) -> u32 {
        self.b as u32
    }
    #[inline]
    pub fn is_container(&self) -> bool {
        self.ty >= T_ARR
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum JErr {
    Syntax,
    Utf8,
    NumRange,
    Depth,
    TooBig,
}

#[derive(Clone, Copy)]
struct Frame {
    psize: u64,
    imin: i64,
    imax: i64,
    open: u32,
    count: u32,
    kbase: u32,
    is_obj: bool,
    vinc: u32,
    kinds: u8,
    from_doc: bool,
    scale: u8,
    str8: bool,
    /// Nesting position (see the predicted-key cache), 0 for a frame copied from a document.
    pos: u32,
    /// Generation of the cache slot this object predicts from, 0 for none.
    kc_gen: u32,
    kc_slot: u8,
    /// A prediction failed or there was none: remember this object's keys when it closes.
    kc_miss: bool,
}

// ---------------------------------------------------------------------------
// Predicted-key cache
// ---------------------------------------------------------------------------
//
// Documents of one shape repeat their member names in the same order. A
// nesting position is a hash of the member indexes that lead to it (all
// elements of an array share one position). The cache remembers the key ids
// of the last object closed at a position, so the parser can confirm the
// expected key with one comparison in place of a hash lookup.

const KC_SLOTS: usize = 256;
const KC_MAX_KEYS: u32 = 256;

#[derive(Default)]
struct KcSlot {
    pos: u32,
    gen: u32,
    ids: Vec<u32>,
}

struct Kc {
    slots: Vec<KcSlot>,
    gen: u32,
}

thread_local! {
    static KC: std::cell::UnsafeCell<Kc> = const { std::cell::UnsafeCell::new(Kc { slots: Vec::new(), gen: 0 }) };
}

/// The cache of this thread. The references handed out never overlap: every
/// use is a short read or write inside one tape method.
#[inline]
fn kc() -> &'static mut Kc {
    KC.with(|k| {
        let k = unsafe { &mut *k.get() };
        if k.slots.is_empty() {
            k.slots.resize_with(KC_SLOTS, KcSlot::default);
        }
        k
    })
}

#[inline]
fn kc_pos(parent_pos: u32, index_in_parent: u32) -> u32 {
    ((parent_pos ^ (index_in_parent.wrapping_add(0x9E37_79B9).wrapping_add(parent_pos << 6).wrapping_add(parent_pos >> 2))).wrapping_mul(0x85EB_CA6B)) | 1
}

#[inline]
fn kc_slot_of(pos: u32) -> usize {
    (pos >> 16) as usize & (KC_SLOTS - 1)
}

pub struct Tape {
    pub ent: Vec<T>,
    pub arena: Vec<u8>,
    stk: Vec<Frame>,
    kstk: Vec<u32>,
    pub depth: u32,
}

/// The buffers of a finished tape, kept for the next one. A command builds a
/// tape or two and drops them, so reusing the buffers saves the allocations.
struct Spare {
    ent: Vec<T>,
    arena: Vec<u8>,
    stk: Vec<Frame>,
    kstk: Vec<u32>,
}

const POOL_MAX: usize = 4;
/// Buffers larger than this are freed, so one large document does not pin memory.
const POOL_ENT_CAP: usize = 4096;
const POOL_ARENA_CAP: usize = 1 << 16;

thread_local! {
    static POOL: std::cell::RefCell<Vec<Spare>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Drop for Tape {
    fn drop(&mut self) {
        self.drop_refs(0, self.ent.len());
        if self.ent.capacity() > POOL_ENT_CAP || self.arena.capacity() > POOL_ARENA_CAP {
            return;
        }
        if self.ent.capacity() == 0 && self.arena.capacity() == 0 && self.stk.capacity() == 0 {
            return;
        }
        let mut s = Spare {
            ent: std::mem::take(&mut self.ent),
            arena: std::mem::take(&mut self.arena),
            stk: std::mem::take(&mut self.stk),
            kstk: std::mem::take(&mut self.kstk),
        };
        s.ent.clear();
        s.arena.clear();
        s.stk.clear();
        s.kstk.clear();
        // The thread may be exiting: then the buffers are simply freed.
        let _ = POOL.try_with(|p| {
            let mut p = p.borrow_mut();
            if p.len() < POOL_MAX {
                p.push(s);
            }
        });
    }
}

#[inline]
fn packed_int_size(v: i64) -> u32 {
    if (0..=PK_INT0_MAX).contains(&v) {
        1
    } else if v == v as i8 as i64 {
        2
    } else if v == v as i16 as i64 {
        3
    } else if v == v as i32 as i64 {
        5
    } else {
        9
    }
}
#[inline]
pub fn packed_dec_size(m: i64, scale: u32) -> u32 {
    if scale > PK_DEC_SCALE_MAX {
        PK_DECX_SIZE as u32
    } else if m == m as i8 as i64 {
        2
    } else if m == m as i16 as i64 {
        3
    } else if m == m as i32 as i64 {
        5
    } else {
        9
    }
}
#[inline]
fn packed_str_size(len: u32) -> u64 {
    if len <= PK_SSTR_MAX {
        1 + len as u64
    } else if len <= PK_LEN16_MAX {
        3 + len as u64
    } else {
        NOFIT
    }
}
#[inline]
fn packed_raw_size(len: u32) -> u64 {
    if len <= PK_RAW8_MAX {
        2 + len as u64
    } else if len <= PK_LEN16_MAX {
        3 + len as u64
    } else {
        NOFIT
    }
}
pub fn int_range_ekind(lo: i64, hi: i64) -> u32 {
    if lo >= i8::MIN as i64 && hi <= i8::MAX as i64 {
        EK_I8
    } else if lo >= i16::MIN as i64 && hi <= i16::MAX as i64 {
        EK_I16
    } else if lo >= i32::MIN as i64 && hi <= i32::MAX as i64 {
        EK_I32
    } else {
        EK_I64
    }
}

impl Default for Tape {
    fn default() -> Self {
        Self::new()
    }
}

impl Tape {
    pub fn new() -> Tape {
        let mut t = match POOL.try_with(|p| p.borrow_mut().pop()).ok().flatten() {
            Some(s) => Tape { ent: s.ent, arena: s.arena, stk: s.stk, kstk: s.kstk, depth: 0 },
            None => Tape { ent: Vec::new(), arena: Vec::new(), stk: Vec::with_capacity(4), kstk: Vec::new(), depth: 0 },
        };
        t.stk.push(Frame {
            psize: 0,
            imin: i64::MAX,
            imax: i64::MIN,
            open: 0,
            count: 0,
            kbase: 0,
            is_obj: false,
            vinc: 1,
            kinds: 0,
            from_doc: false,
            scale: 0,
            str8: false,
            pos: 0,
            kc_gen: 0,
            kc_slot: 0,
            kc_miss: false,
        });
        t
    }

    pub fn with_capacity(entries: usize, arena: usize) -> Tape {
        let mut t = Tape::new();
        t.ent.reserve(entries);
        t.arena.reserve(arena);
        t
    }

    /// Releases the key references of entries [from, to).
    pub fn drop_refs(&mut self, from: usize, to: usize) {
        let main = keys::on_main();
        for i in from..to {
            let e = &mut self.ent[i];
            if e.ty == T_KEY && e.fl & FL_REF != 0 {
                keys::decr(e.a, main);
                e.fl &= !FL_REF;
            }
        }
    }

    /// Takes the entries out with their references (the emitter moves them
    /// into the document).
    pub fn into_parts(mut self) -> (Vec<T>, Vec<u8>) {
        (std::mem::take(&mut self.ent), std::mem::take(&mut self.arena))
    }

    #[inline]
    pub fn text(&self, e: &T) -> &[u8] {
        &self.arena[e.b as usize..e.b as usize + e.a as usize]
    }

    #[inline]
    fn top(&mut self) -> &mut Frame {
        let n = self.stk.len();
        &mut self.stk[n - 1]
    }

    #[inline]
    fn count_value(&mut self, psize: u64, kind: u8) {
        let f = self.top();
        f.psize += psize;
        f.kinds |= kind;
        f.count += f.vinc;
    }

    pub fn null(&mut self) {
        self.ent.push(T { ty: T_NULL, ..T::default() });
        self.count_value(1, KIND_LIT);
    }
    pub fn boolean(&mut self, v: bool) {
        self.ent.push(T { ty: if v { T_TRUE } else { T_FALSE }, ..T::default() });
        self.count_value(1, KIND_LIT);
    }
    #[inline]
    pub fn int(&mut self, v: i64) {
        self.ent.push(T { ty: T_INT, b: v as u64, ..T::default() });
        let f = self.top();
        f.psize += packed_int_size(v) as u64;
        f.kinds |= KIND_INT;
        f.count += f.vinc;
        f.imin = f.imin.min(v);
        f.imax = f.imax.max(v);
    }
    pub fn dbl(&mut self, bits: u64) {
        self.ent.push(T { ty: T_DBL, b: bits, ..T::default() });
        self.count_value(9, KIND_DBL);
    }
    pub fn dec(&mut self, m: i64, scale: u32) {
        self.ent.push(T { ty: T_DEC, sc: scale as u8, b: m as u64, ..T::default() });
        let f = self.top();
        f.psize += packed_dec_size(m, scale) as u64;
        f.kinds |= KIND_DEC;
        f.count += f.vinc;
        f.imin = f.imin.min(m);
        f.imax = f.imax.max(m);
        if f.scale == SCALE_NONE {
            f.scale = scale as u8;
        } else if f.scale != scale as u8 {
            f.scale = SCALE_MIXED;
        }
    }
    pub fn string(&mut self, s: &[u8], noesc: bool) {
        let off = self.arena.len();
        let n = s.len();
        self.arena.reserve(n);
        // SAFETY: n bytes were reserved past the current length.
        unsafe {
            copy_short(s.as_ptr(), self.arena.as_mut_ptr().add(off), n);
            self.arena.set_len(off + n);
        }
        self.str_entry(off as u64, n as u32, noesc);
    }
    /// A string whose bytes are already at the arena tail [off, off+len).
    pub fn str_at(&mut self, off: usize, len: u32, noesc: bool) {
        self.str_entry(off as u64, len, noesc);
    }
    fn str_entry(&mut self, off: u64, len: u32, noesc: bool) {
        self.ent.push(T { ty: T_STR, fl: if noesc { FL_NOESC } else { 0 }, a: len, b: off, ..T::default() });
        let f = self.top();
        f.psize += packed_str_size(len);
        f.kinds |= if len <= EK_STR_MAX { KIND_STR } else { KIND_OTHER };
        f.count += f.vinc;
        if len as usize > W_STR_MAX {
            f.str8 = true;
        }
    }
    pub fn raw(&mut self, s: &[u8]) {
        let off = self.arena.len() as u64;
        self.arena.extend_from_slice(s);
        self.ent.push(T { ty: T_RAW, a: s.len() as u32, b: off, ..T::default() });
        self.count_value(packed_raw_size(s.len() as u32), KIND_OTHER);
    }

    /// Writes a number token as the engine classifies it.
    #[inline]
    pub fn number(&mut self, k: &num::NumTok, trusted: bool) -> Result<(), JErr> {
        // Most numbers are integers that fit: no need to classify them.
        if k.isint && !k.overflow && !k.neg && k.v <= i64::MAX as u64 {
            self.int(k.v as i64);
            return Ok(());
        }
        let (cls, overflow) = num::classify(k);
        match cls {
            NumClass::Int(v) => self.int(v),
            NumClass::Dec(m, s) => self.dec(m, s),
            NumClass::Dbl(d) => self.dbl(d.to_bits()),
            NumClass::Raw => {
                if overflow && !trusted {
                    return Err(JErr::NumRange);
                }
                self.raw(k.s);
            }
        }
        Ok(())
    }

    /// A computed double: a decimal when its canonical text is short plain notation.
    pub fn computed_double(&mut self, d: f64) {
        match num::classify_double(d) {
            NumClass::Dec(m, s) => self.dec(m, s),
            _ => self.dbl(d.to_bits()),
        }
    }

    /// Writes the key entry of the next member; takes over one reference.
    pub fn key(&mut self, id: u32) {
        self.kstk.push(self.ent.len() as u32);
        self.ent.push(T { ty: T_KEY, fl: FL_REF, a: id, ..T::default() });
        let f = self.top();
        f.psize += varint_size(id) as u64;
        f.count += 1;
    }

    /// A member name read from JSON text. Tries the key predicted for this
    /// position before the hash lookup.
    #[inline]
    pub fn key_text(&mut self, name: &[u8], noesc: bool) {
        let (gen, slot, count) = {
            let f = self.top();
            (f.kc_gen, f.kc_slot as usize, f.count)
        };
        if gen != 0 {
            let c = &kc().slots[slot];
            if c.gen == gen && (count as usize) < c.ids.len() {
                let id = c.ids[count as usize];
                if keys::name_is(id, name) {
                    keys::incr_found(id);
                    return self.key(id);
                }
            }
            if count < KC_MAX_KEYS {
                self.top().kc_miss = true;
            }
        }
        self.key(keys::intern(name, noesc));
    }

    /// A key copied from a document: takes a new reference.
    pub fn key_id(&mut self, id: u32) {
        keys::incr(id);
        self.key(id);
    }

    /// Opens a container. `from_doc` says member names are already unique.
    pub fn open(&mut self, is_obj: bool, from_doc: bool) -> Result<(), JErr> {
        let idx = self.ent.len() as u32;
        self.ent.push(T { ty: if is_obj { T_OBJ } else { T_ARR }, ..T::default() });
        let f = Frame {
            psize: 0,
            imin: i64::MAX,
            imax: i64::MIN,
            open: idx,
            count: 0,
            kbase: self.kstk.len() as u32,
            is_obj,
            vinc: (!is_obj) as u32,
            kinds: 0,
            from_doc,
            scale: SCALE_NONE,
            str8: false,
            pos: 0,
            kc_gen: 0,
            kc_slot: 0,
            kc_miss: false,
        };
        let mut f = f;
        if !from_doc {
            let par = self.stk.last().unwrap();
            f.pos = kc_pos(par.pos, if par.is_obj { par.count } else { 0xFFFF });
            if is_obj {
                let slot = kc_slot_of(f.pos);
                f.kc_slot = slot as u8;
                let c = &kc().slots[slot];
                if c.pos == f.pos && c.gen != 0 {
                    f.kc_gen = c.gen;
                } else {
                    f.kc_miss = true;
                }
            }
        }
        self.stk.push(f);
        let d = self.stk.len() as u32 - 1;
        if d > self.depth {
            self.depth = d;
        }
        Ok(())
    }

    pub fn level(&self) -> usize {
        self.stk.len() - 1
    }

    pub fn close(&mut self) {
        let f = *self.top();
        let mut ekind = EK_NONE;
        let mut scale = 0u8;
        let wide;
        let total: u64;
        let cap_bytes = CAP_BYTES.load(Ordering::Relaxed) as u64;
        let cap_entries = CAP_ENTRIES.load(Ordering::Relaxed);
        let mut psize = f.psize;
        let mut count = f.count;
        if f.is_obj {
            if f.kc_miss && f.count <= KC_MAX_KEYS {
                // Remember the keys in the order the text gave them.
                let k = kc();
                k.gen = k.gen.wrapping_add(1);
                if k.gen == 0 {
                    k.gen = 1; // 0 means empty
                }
                let gen = k.gen;
                let c = &mut k.slots[f.kc_slot as usize];
                c.ids.clear();
                for &e in &self.kstk[f.kbase as usize..] {
                    c.ids.push(self.ent[e as usize].a);
                }
                c.pos = f.pos;
                c.gen = gen;
            }
            if !f.from_doc && self.has_duplicate(f.kbase as usize) {
                let (p, c) = self.dedupe(&f);
                psize = p;
                count = c;
            }
            self.kstk.truncate(f.kbase as usize);
            wide = psize > PK_NARROW_MAX as u64 || count > PK_NARROW_MAX;
            total = psize + if wide { PK_HDR_WIDE } else { PK_HDR_NARROW } as u64;
        } else {
            if count > 0 && f.kinds == KIND_INT {
                ekind = int_range_ekind(f.imin, f.imax);
            } else if count > 0 && f.kinds == KIND_DBL {
                ekind = EK_F64;
            } else if count > 0 && f.kinds == KIND_DEC && f.scale != SCALE_MIXED {
                ekind = EK_DEC_BASE + int_range_ekind(f.imin, f.imax);
                scale = f.scale;
            }
            if ekind != EK_NONE {
                wide = count > PK_NARROW_MAX;
                total = count as u64 * EK_WIDTH[ekind as usize] as u64 + if wide { 3 } else { 2 } + (scale != 0) as u64;
            } else {
                wide = psize > PK_NARROW_MAX as u64 || count > PK_NARROW_MAX;
                total = psize + if wide { PK_HDR_WIDE } else { PK_HDR_NARROW } as u64;
            }
        }
        let fits = total <= cap_bytes && count <= cap_entries;
        if !fits && !f.is_obj && ekind == EK_NONE && count > 0 {
            if f.kinds == KIND_STR && f.str8 {
                ekind = EK_STR;
            } else if f.kinds == KIND_LIT {
                ekind = EK_LIT;
            }
        }
        let open = f.open as usize;
        let span = (self.ent.len() - open) as u64;
        let e = &mut self.ent[open];
        e.fl = if wide { FL_WIDE } else { 0 };
        e.ek = ekind as u8;
        e.sc = scale;
        e.a = count;
        e.b = (span << 32) | if fits { total as u32 as u64 } else { NOFIT32 as u64 };
        self.stk.pop();
        self.count_value(if fits { total } else { NOFIT }, KIND_OTHER);
    }

    fn has_duplicate(&self, kbase: usize) -> bool {
        let ks = &self.kstk[kbase..];
        let n = ks.len();
        if n < 2 {
            return false;
        }
        let mut seen = [0u64; 4];
        let mut i = 0;
        while i < n {
            let id = self.ent[ks[i] as usize].a;
            if id >= 256 {
                break;
            }
            let bit = 1u64 << (id & 63);
            if seen[(id >> 6) as usize] & bit != 0 {
                return true;
            }
            seen[(id >> 6) as usize] |= bit;
            i += 1;
        }
        if i == n {
            return false;
        }
        let mut set = std::collections::HashSet::with_capacity(n);
        for &k in ks {
            if !set.insert(self.ent[k as usize].a) {
                return true;
            }
        }
        false
    }

    /// Resolves duplicate names as the module does: the later value takes the
    /// earlier member's position. Returns the new packed size and count.
    fn dedupe(&mut self, f: &Frame) -> (u64, u32) {
        let kbase = f.kbase as usize;
        let ks: Vec<u32> = self.kstk[kbase..].to_vec();
        let mut first: Vec<usize> = Vec::new(); // key entry of the i-th distinct key
        let mut value: Vec<usize> = Vec::new();
        let mut index: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
        for &kj in &ks {
            let kj = kj as usize;
            let id = self.ent[kj].a;
            if let Some(&s) = index.get(&id) {
                let old = value[s];
                let span = self.ent[old].span_of();
                self.drop_refs(old, old + span);
                self.drop_refs(kj, kj + 1);
                value[s] = kj + 1;
            } else {
                index.insert(id, first.len());
                first.push(kj);
                value.push(kj + 1);
            }
        }
        let base = f.open as usize + 1;
        let mut tmp: Vec<T> = Vec::with_capacity(self.ent.len() - base);
        let mut psize = 0u64;
        for i in 0..first.len() {
            let v = value[i];
            let span = self.ent[v].span_of();
            psize += varint_size(self.ent[first[i]].a) as u64 + self.packed_size(v);
            tmp.push(self.ent[first[i]]);
            tmp.extend_from_slice(&self.ent[v..v + span]);
        }
        self.ent.truncate(base);
        self.ent.extend_from_slice(&tmp);
        (psize, first.len() as u32)
    }

    /// Exact packed size of the value at idx, or NOFIT.
    pub fn packed_size(&self, idx: usize) -> u64 {
        let e = &self.ent[idx];
        match e.ty {
            T_NULL | T_FALSE | T_TRUE => 1,
            T_INT => packed_int_size(e.b as i64) as u64,
            T_DBL => 9,
            T_DEC => packed_dec_size(e.b as i64, e.sc as u32) as u64,
            T_STR => packed_str_size(e.a),
            T_RAW => packed_raw_size(e.a),
            _ => {
                if e.fits() {
                    e.psize() as u64
                } else {
                    NOFIT
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tokeniser
// ---------------------------------------------------------------------------

const SWAR_ONES: u64 = 0x0101_0101_0101_0101;
const SWAR_HIGHS: u64 = 0x8080_8080_8080_8080;

/// Advances over string bytes that need no attention: everything but '"',
/// '\\' and control bytes. Eight bytes at a time.
#[inline]
/// `seen` collects the OR of the bytes passed, so the caller knows whether
/// any was outside ASCII without reading the string a second time.
#[inline(always)]
fn scan_plain(s: &[u8], mut i: usize, seen: &mut u64) -> usize {
    let n = s.len();
    while i + 8 <= n {
        // SAFETY: i + 8 <= n.
        let w = u64::from_le(unsafe { std::ptr::read_unaligned(s.as_ptr().add(i) as *const u64) });
        let quote = w ^ (SWAR_ONES * b'"' as u64);
        let bslash = w ^ (SWAR_ONES * b'\\' as u64);
        let low = (w.wrapping_sub(SWAR_ONES * 0x20) | quote.wrapping_sub(SWAR_ONES) | bslash.wrapping_sub(SWAR_ONES))
            & !w
            & SWAR_HIGHS;
        if low != 0 {
            // A byte with its high bit set is never reported here (`& !w`),
            // so every byte below the first report is a plain one.
            let k = low.trailing_zeros() & !7;
            *seen |= w & ((1u64 << k) - 1);
            return i + (k >> 3) as usize;
        }
        *seen |= w;
        i += 8;
    }
    while i < n {
        let c = s[i];
        if c == b'"' || c == b'\\' || c < 0x20 {
            break;
        }
        *seen |= c as u64;
        i += 1;
    }
    i
}

#[inline]
fn hex4(p: &[u8]) -> Option<u32> {
    if p.len() < 4 {
        return None;
    }
    let mut v = 0u32;
    for &c in &p[..4] {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            _ => match c | 0x20 {
                l @ b'a'..=b'f' => l - b'a' + 10,
                _ => return None,
            },
        };
        v = (v << 4) | d as u32;
    }
    Some(v)
}

fn utf8_encode(out: &mut Vec<u8>, cp: u32) {
    let mut b = [0u8; 4];
    let s = char::from_u32(cp).unwrap().encode_utf8(&mut b);
    out.extend_from_slice(s.as_bytes());
}

/// Decodes the escape at s[*p] == '\\'. Appends to `out`.
fn lex_escape(s: &[u8], p: &mut usize, out: &mut Vec<u8>, needs_escape: &mut bool) -> bool {
    if s.len() - *p < 2 {
        return false;
    }
    let c = s[*p + 1];
    let mut q = *p + 2;
    let cp: u32 = match c {
        b'"' => b'"' as u32,
        b'\\' => b'\\' as u32,
        b'/' => b'/' as u32,
        b'b' => 8,
        b'f' => 12,
        b'n' => 10,
        b'r' => 13,
        b't' => 9,
        b'u' => {
            let Some(mut cp) = hex4(&s[q..]) else { return false };
            q += 4;
            if (0xD800..=0xDBFF).contains(&cp) {
                if s.len() - q < 6 || s[q] != b'\\' || s[q + 1] != b'u' {
                    return false;
                }
                let Some(low) = hex4(&s[q + 2..]) else { return false };
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return false;
                }
                q += 6;
                cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
            } else if (0xDC00..=0xDFFF).contains(&cp) {
                return false;
            }
            cp
        }
        _ => return false,
    };
    if cp < 0x20 || cp == b'"' as u32 || cp == b'\\' as u32 {
        *needs_escape = true;
    }
    utf8_encode(out, cp);
    *p = q;
    true
}

pub struct Parsed {
    pub tape: Tape,
}

/// Parses one JSON text into a tape. `trusted` skips the UTF-8 and number
/// range checks. `max_depth` 0 means no limit. A duplicate member name keeps
/// the last value at the first position.
pub fn parse(s: &[u8], trusted: bool, max_depth: u32) -> Result<Tape, (JErr, usize)> {
    if s.len() > (1usize << 29) {
        return Err((JErr::TooBig, 0));
    }
    let mut t = Tape::with_capacity(s.len() / 6 + 16, s.len() / 4 + 16);
    match parse_into(&mut t, s, trusted, max_depth) {
        Ok(()) => Ok(t),
        Err(e) => Err(e),
    }
}

/// Reads a string whose opening quote was consumed. On success returns the
/// (start, end) of the raw bytes when there is no escape (`None` buf), or
/// the decoded bytes were appended to `esc`.
fn lex_string(
    s: &[u8],
    p: &mut usize,
    trusted: bool,
    esc: &mut Vec<u8>,
) -> Result<(usize, usize, bool, bool), (JErr, usize)> {
    // returns (start, end, noesc, escaped_into_esc)
    let start = *p;
    let n = s.len();
    let mut i = start;
    let mut seen = 0u64;
    loop {
        let j = scan_plain(s, i, &mut seen);
        if j >= n {
            return Err((JErr::Syntax, j));
        }
        let c = s[j];
        if c == b'"' {
            if !trusted && seen & SWAR_HIGHS != 0 {
                if let Err(e) = std::str::from_utf8(&s[start..j]) {
                    return Err((JErr::Utf8, start + e.valid_up_to()));
                }
            }
            *p = j + 1;
            return Ok((start, j, true, false));
        }
        if c == b'\\' {
            i = j;
            break;
        }
        return Err((JErr::Syntax, j)); // control byte
    }
    // there is an escape: decode into `esc`
    esc.clear();
    let mut seg = start;
    let mut needs_escape = false;
    let mut q = i;
    loop {
        // plain run seg..q
        if !trusted && s[seg..q].iter().any(|&b| b >= 0x80) {
            if let Err(e) = std::str::from_utf8(&s[seg..q]) {
                return Err((JErr::Utf8, seg + e.valid_up_to()));
            }
        }
        esc.extend_from_slice(&s[seg..q]);
        if q >= n {
            return Err((JErr::Syntax, q));
        }
        let c = s[q];
        if c == b'"' {
            *p = q + 1;
            return Ok((0, esc.len(), !needs_escape, true));
        }
        if c == b'\\' {
            if !lex_escape(s, &mut q, esc, &mut needs_escape) {
                return Err((JErr::Syntax, q));
            }
            seg = q;
            q = scan_plain(s, q, &mut seen);
            continue;
        }
        return Err((JErr::Syntax, q)); // control byte
    }
}

#[inline]
fn skip_ws(s: &[u8], mut p: usize) -> usize {
    while p < s.len() && matches!(s[p], b' ' | b'\n' | b'\r' | b'\t') {
        p += 1;
    }
    p
}

pub fn parse_into(t: &mut Tape, s: &[u8], trusted: bool, max_depth: u32) -> Result<(), (JErr, usize)> {
    let mut p = 0usize;
    let mut esc: Vec<u8> = Vec::new();
    if s.len() >= 3 && &s[..3] == b"\xEF\xBB\xBF" {
        p = 3;
    }
    #[derive(PartialEq)]
    enum St {
        Value,
        After,
        Key,
    }
    let mut st = St::Value;
    let base_level = t.level();
    loop {
        p = skip_ws(s, p);
        match st {
            St::Value => {
                if p >= s.len() {
                    return Err((JErr::Syntax, p));
                }
                let c = s[p];
                match c {
                    b'{' | b'[' => {
                        if max_depth != 0 && (t.level() - base_level) as u32 >= max_depth {
                            return Err((JErr::Depth, p));
                        }
                        let is_obj = c == b'{';
                        t.open(is_obj, false).map_err(|e| (e, p))?;
                        p += 1;
                        p = skip_ws(s, p);
                        if p < s.len() && s[p] == if is_obj { b'}' } else { b']' } {
                            p += 1;
                            t.close();
                            st = St::After;
                        } else if is_obj {
                            st = St::Key;
                        } // else stay at Value for first element
                    }
                    b'"' => {
                        p += 1;
                        let (a, b, noesc, escaped) = lex_string(s, &mut p, trusted, &mut esc)?;
                        if escaped {
                            t.string(&esc[a..b], noesc);
                        } else {
                            t.string(&s[a..b], noesc);
                        }
                        st = St::After;
                    }
                    b't' => {
                        if s[p..].starts_with(b"true") {
                            t.boolean(true);
                            p += 4;
                            st = St::After;
                        } else {
                            return Err((JErr::Syntax, p));
                        }
                    }
                    b'f' => {
                        if s[p..].starts_with(b"false") {
                            t.boolean(false);
                            p += 5;
                            st = St::After;
                        } else {
                            return Err((JErr::Syntax, p));
                        }
                    }
                    b'n' => {
                        if s[p..].starts_with(b"null") {
                            t.null();
                            p += 4;
                            st = St::After;
                        } else {
                            return Err((JErr::Syntax, p));
                        }
                    }
                    b'-' | b'0'..=b'9' => {
                        let Some(k) = num::lex_number(&s[p..]) else { return Err((JErr::Syntax, p)) };
                        let len = k.s.len();
                        t.number(&k, trusted).map_err(|e| (e, p))?;
                        p += len;
                        st = St::After;
                    }
                    _ => return Err((JErr::Syntax, p)),
                }
            }
            St::Key => {
                if p >= s.len() || s[p] != b'"' {
                    return Err((JErr::Syntax, p));
                }
                p += 1;
                let (a, b, noesc, escaped) = lex_string(s, &mut p, trusted, &mut esc)?;
                if escaped {
                    t.key_text(&esc[a..b], noesc);
                } else {
                    t.key_text(&s[a..b], noesc);
                }
                p = skip_ws(s, p);
                if p >= s.len() || s[p] != b':' {
                    return Err((JErr::Syntax, p));
                }
                p += 1;
                st = St::Value;
            }
            St::After => {
                if t.level() == base_level {
                    if p != s.len() {
                        return Err((JErr::Syntax, p));
                    }
                    return Ok(());
                }
                let is_obj = t.stk.last().unwrap().is_obj;
                if p >= s.len() {
                    return Err((JErr::Syntax, p));
                }
                let c = s[p];
                if c == b',' {
                    p += 1;
                    st = if is_obj { St::Key } else { St::Value };
                } else if (is_obj && c == b'}') || (!is_obj && c == b']') {
                    p += 1;
                    t.close();
                    // stays in After
                } else {
                    return Err((JErr::Syntax, p));
                }
            }
        }
    }
}
