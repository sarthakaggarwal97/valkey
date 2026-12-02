//! Changing a document (json_engine.c section 11). A change names a value by
//! its locator. The locator is followed through spine containers, slot by
//! slot, to the "site". A spine ARRAY, OBJECT or TARRAY node is changed
//! directly (a slot is written, elements are moved, the node is grown). A
//! change inside a PACKED node is made in place when the new scalar has the
//! same encoded size, else that one node (at most `max-packed-bytes`) is
//! re-emitted through a tape. The whole document is never re-serialised.

use crate::alloc::{node_alloc, node_free, node_realloc, reset_acct, take_acct};
use crate::emit::*;
use crate::format::*;
use crate::keys;
use crate::num;
use crate::read::*;
use crate::small::Small;
use crate::tape::{self, *};

/// The packed bytes of one value: inline unless the value is large.
type Buf = Small<u8, 64>;

/// One step of a locator: in an array `keyid` is 0 and `pos` is the index;
/// in an object `keyid` identifies the member.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub pos: u32,
    pub keyid: u32,
}

pub enum Op<'a> {
    /// Replace the value with a copy of the tape's value.
    Replace(&'a Tape),
    /// Append bytes to the string.
    StrAppend(&'a [u8]),
    /// Insert copies before element `index` of the array (== len appends).
    ArrInsert { index: u32, vals: &'a [Tape] },
    /// Keep `count` elements from `start`.
    ArrTrim { start: u32, count: u32 },
    /// Add a member that is absent.
    ObjAdd { name: &'a [u8], val: &'a Tape },
    /// Remove an array element or an object member of the container.
    RemoveChild(Step),
}

// ---------------------------------------------------------------------------
// Values to tapes
// ---------------------------------------------------------------------------

pub fn push_sc(t: &mut Tape, s: &Sc) {
    match *s {
        Sc::Null => t.null(),
        Sc::False => t.boolean(false),
        Sc::True => t.boolean(true),
        Sc::Int(v) => t.int(v),
        Sc::Dbl(b) => t.dbl(b),
        Sc::Dec(m, sc) => t.dec(m, sc),
        Sc::Raw(x) => t.raw(x.bytes()),
        Sc::Str(x) => t.string(x.bytes(), x.noesc),
    }
}

/// Copies the value at `r` into the tape (document to tape).
/// shortcut: recursive on document depth (<= 1024 for loaded documents, 128 for
/// clients), so the stack stays small; use an explicit stack to lift the limit.
pub fn copy_ref(r: &Ref, t: &mut Tape) {
    if let Some(s) = scalar(r) {
        push_sc(t, &s);
        return;
    }
    let c = cont(r).unwrap();
    let obj = is_object(&c);
    let _ = t.open(obj, true);
    for (id, child) in iter(&c) {
        if obj {
            t.key_id(id);
        }
        copy_ref(&child, t);
    }
    t.close();
}

/// Replays a closed tape into another tape being built.
pub fn append_tape(t: &mut Tape, src: &Tape) {
    let mut ends: Vec<usize> = Vec::new();
    for (i, e) in src.ent.iter().enumerate() {
        while ends.last() == Some(&i) {
            t.close();
            ends.pop();
        }
        match e.ty {
            T_NULL => t.null(),
            T_FALSE => t.boolean(false),
            T_TRUE => t.boolean(true),
            T_INT => t.int(e.b as i64),
            T_DBL => t.dbl(e.b),
            T_DEC => t.dec(e.b as i64, e.sc as u32),
            T_STR => t.string(src.text(e), e.fl & FL_NOESC != 0),
            T_RAW => t.raw(src.text(e)),
            T_KEY => t.key_id(e.a),
            _ => {
                let _ = t.open(e.ty == T_OBJ, true);
                ends.push(i + e.span_of());
            }
        }
    }
    while ends.pop().is_some() {
        t.close();
    }
}

/// Deep copy of a document.
pub fn doc_copy(d: u64) -> u64 {
    if d == 0 {
        return 0;
    }
    let mut t = Tape::new();
    copy_ref(&Ref::W(d), &mut t);
    emit_root(t)
}

// ---------------------------------------------------------------------------
// Copy with an edit (tape re-emit of one node)
// ---------------------------------------------------------------------------

fn apply_at(r: &Ref, op: &Op, t: &mut Tape) {
    match op {
        Op::Replace(src) => append_tape(t, src),
        Op::StrAppend(b) => {
            if let Some(Sc::Str(s)) = scalar(r) {
                let mut v = Vec::with_capacity(s.bytes().len() + b.len());
                v.extend_from_slice(s.bytes());
                v.extend_from_slice(b);
                let noesc = s.noesc && bytes_no_escape(b);
                t.string(&v, noesc);
            } else {
                copy_ref(r, t);
            }
        }
        Op::ArrInsert { index, vals } => {
            let Some(c) = cont(r) else { return copy_ref(r, t) };
            let _ = t.open(false, true);
            let mut n = 0u32;
            for (_, ch) in iter(&c) {
                if n == *index {
                    for v in vals.iter() {
                        append_tape(t, v);
                    }
                }
                copy_ref(&ch, t);
                n += 1;
            }
            if n <= *index {
                for v in vals.iter() {
                    append_tape(t, v);
                }
            }
            t.close();
        }
        Op::ArrTrim { start, count } => {
            let Some(c) = cont(r) else { return copy_ref(r, t) };
            let _ = t.open(false, true);
            for (n, (_, ch)) in iter(&c).enumerate() {
                let n = n as u32;
                if n >= *start && n < start.saturating_add(*count) {
                    copy_ref(&ch, t);
                }
            }
            t.close();
        }
        Op::ObjAdd { name, val } => {
            let Some(c) = cont(r) else { return copy_ref(r, t) };
            let _ = t.open(true, true);
            for (id, ch) in iter(&c) {
                t.key_id(id);
                copy_ref(&ch, t);
            }
            t.key(keys::intern(name, bytes_no_escape(name)));
            append_tape(t, val);
            t.close();
        }
        Op::RemoveChild(step) => {
            let Some(c) = cont(r) else { return copy_ref(r, t) };
            let obj = is_object(&c);
            let _ = t.open(obj, true);
            for (n, (id, ch)) in iter(&c).enumerate() {
                if (obj && id == step.keyid) || (!obj && n as u32 == step.pos) {
                    continue;
                }
                if obj {
                    t.key_id(id);
                }
                copy_ref(&ch, t);
            }
            t.close();
        }
    }
}

fn copy_edit(r: &Ref, rel: &[Step], op: &Op, t: &mut Tape) {
    if rel.is_empty() {
        return apply_at(r, op, t);
    }
    let Some(c) = cont(r) else { return copy_ref(r, t) };
    let obj = is_object(&c);
    let _ = t.open(obj, true);
    let step = rel[0];
    for (n, (id, ch)) in iter(&c).enumerate() {
        if obj {
            t.key_id(id);
        }
        if (obj && id == step.keyid) || (!obj && n as u32 == step.pos) {
            copy_edit(&ch, &rel[1..], op, t);
        } else {
            copy_ref(&ch, t);
        }
    }
    t.close();
}

pub fn bytes_no_escape(s: &[u8]) -> bool {
    s.iter().all(|&c| c >= 0x20 && c != b'"' && c != b'\\')
}

// ---------------------------------------------------------------------------
// In-place scalar replacement inside a packed node
// ---------------------------------------------------------------------------

/// Packed encoding of the single scalar in `t` into `buf`. None if `t` is not
/// one scalar.
fn encode_scalar(t: &Tape, buf: &mut Buf) -> Option<()> {
    if t.ent.len() != 1 {
        return None;
    }
    let e = &t.ent[0];
    let n = match e.ty {
        T_NULL | T_FALSE | T_TRUE => 1,
        T_INT => 9,
        T_DBL => 9,
        T_DEC => 10,
        T_STR => 3 + e.a as usize,
        T_RAW => 3 + e.a as usize,
        _ => return None,
    };
    buf.resize(n, 0);
    unsafe {
        let o = buf.as_mut_ptr();
        let end = match e.ty {
            T_NULL => {
                *o = PK_NULL;
                o.add(1)
            }
            T_FALSE => {
                *o = PK_FALSE;
                o.add(1)
            }
            T_TRUE => {
                *o = PK_TRUE;
                o.add(1)
            }
            T_INT => pack_int(o, e.b as i64),
            T_DBL => {
                *o = PK_F64;
                st64(o.add(1), e.b);
                o.add(9)
            }
            T_DEC => pack_decimal(o, e.b as i64, e.sc as u32),
            T_STR => pack_string(o, t.text(e), e.fl & FL_NOESC != 0),
            _ => pack_raw(o, t.text(e)),
        };
        buf.truncate(end as usize - o as usize);
    }
    Some(())
}

/// Packed encoding of the value in `t` into `buf`: a scalar, or a container
/// that fits one packed node. None otherwise. The bytes of a container name
/// its keys by id; the caller takes the references (`take_key_refs`) once the
/// bytes are certain to go into a document.
fn encode_value(t: &Tape, buf: &mut Buf) -> Option<()> {
    let e = t.ent.first()?;
    if !e.is_container() {
        return encode_scalar(t, buf);
    }
    if !e.fits() {
        return None;
    }
    let n = e.psize() as usize;
    buf.resize(n, 0);
    unsafe {
        let end = pack_value(t, 0, buf.as_mut_ptr());
        debug_assert_eq!(end as usize - buf.as_ptr() as usize, n);
        let _ = end;
    }
    Some(())
}

/// One reference for the document on every key of a tape the caller keeps.
fn take_key_refs(t: &Tape) {
    for e in &t.ent {
        if e.ty == T_KEY {
            keys::incr(e.a);
        }
    }
}

/// Walks `rel` through the packed value at `p`; returns the target pointer.
unsafe fn packed_walk(p: *const u8, rel: &[Step]) -> Option<Ref> {
    let mut cur = Ref::P(p);
    for s in rel {
        let c = cont(&cur)?;
        cur = if is_object(&c) { object_get(&c, s.keyid)? } else { array_get(&c, s.pos)? };
    }
    Some(cur)
}

/// Tries to overwrite the scalar at the end of `rel` inside the packed node
/// without changing its size. Returns true on success.
unsafe fn packed_inplace(node: *mut u8, rel: &[Step], op: &Op) -> bool {
    let Op::Replace(t) = op else { return false };
    if rel.is_empty() {
        return false;
    }
    let Some(target) = packed_walk(node.add(PACKED_HDR), rel) else { return false };
    let e = &t.ent[0];
    match target {
        Ref::P(p) => {
            if t.ent.len() != 1 || pk_is_nested(*p) || pk_is_typed(*p) {
                return false;
            }
            let mut buf = Buf::new();
            if encode_scalar(t, &mut buf).is_none() {
                return false;
            }
            let old = pk_skip(p) as usize - p as usize;
            if buf.len() != old {
                return false;
            }
            std::ptr::copy_nonoverlapping(buf.as_ptr(), p as *mut u8, old);
            true
        }
        Ref::PE(p, ek, sc) => typed_elem_write(p as *mut u8, ek as u32, sc as u32, t, e),
        _ => false,
    }
}

/// Writes the single scalar of `t` into a typed-array element if it has the
/// element's kind and fits its width.
unsafe fn typed_elem_write(p: *mut u8, ek: u32, sc: u32, t: &Tape, e: &T) -> bool {
    if t.ent.len() != 1 {
        return false;
    }
    if ek == EK_F64 {
        if e.ty == T_DBL {
            st64(p, e.b);
            return true;
        }
        return false;
    }
    if ek_is_dec(ek) {
        if e.ty == T_DEC && e.sc as u32 == sc && fits_width(e.b as i64, ek_int_kind(ek)) {
            ek_store_int(p, ek, e.b as i64);
            return true;
        }
        return false;
    }
    if ek_is_int(ek) && e.ty == T_INT && fits_width(e.b as i64, ek) {
        ek_store_int(p, ek, e.b as i64);
        return true;
    }
    false
}

fn fits_width(v: i64, ik: u32) -> bool {
    match ik {
        EK_I8 => v == v as i8 as i64,
        EK_I16 => v == v as i16 as i64,
        EK_I32 => v == v as i32 as i64,
        _ => true,
    }
}

// ---------------------------------------------------------------------------
// Spine and typed array node changes
// ---------------------------------------------------------------------------

unsafe fn array_grow(node: *mut u8, need: u32) -> *mut u8 {
    let cap = ld32(node.add(SPINE_CAP));
    if need <= cap {
        return node;
    }
    let newcap = need.max(cap + cap / 2 + 4);
    let n = node_realloc(node, SPINE_HDR + newcap as usize * 8);
    st32(n.add(SPINE_CAP), newcap);
    n
}

/// Converts a TARRAY node into an ARRAY node of words.
unsafe fn tarray_to_array(w: u64) -> u64 {
    let n = word_node(w);
    let len = node_len(n);
    let arr = new_spine_node(false, len);
    for i in 0..len {
        let s = scalar(&Ref::TE(n, i)).unwrap();
        *node_words(arr).add(i as usize) = match s {
            Sc::Null => W_NULL,
            Sc::False => W_FALSE,
            Sc::True => W_TRUE,
            Sc::Int(v) => emit_int(v),
            Sc::Dbl(b) => emit_double(b),
            Sc::Dec(m, sc) => emit_decimal(m, sc),
            Sc::Str(x) => emit_text(x.bytes(), x.noesc, false),
            Sc::Raw(x) => emit_text(x.bytes(), true, true),
        };
    }
    node_free(n);
    node_word(arr)
}

unsafe fn tarray_compatible(n: *const u8, t: &Tape) -> bool {
    if t.ent.len() != 1 {
        return false;
    }
    let e = &t.ent[0];
    let ek = *n.add(TARRAY_EKIND) as u32;
    if ek == EK_F64 {
        return e.ty == T_DBL;
    }
    if ek_is_dec(ek) {
        return e.ty == T_DEC && e.sc == *n.add(TARRAY_SCALE) && fits_width(e.b as i64, ek_int_kind(ek));
    }
    ek_is_int(ek) && e.ty == T_INT && fits_width(e.b as i64, ek)
}

/// Applies a container-level op to the node word at `*slot`. Returns false
/// when the op needs the generic path (tape re-emit of the whole node).
unsafe fn container_op(slot: *mut u64, op: &Op) -> bool {
    let w = *slot;
    let n = word_node(w);
    let main = keys::on_main();
    match (node_kind(n), op) {
        (NK_ARRAY, Op::ArrInsert { index, vals }) => {
            let len = node_len(n);
            let k = vals.len() as u32;
            let n2 = array_grow(n, len + k);
            let words = node_words(n2);
            let idx = (*index).min(len) as usize;
            std::ptr::copy(words.add(idx), words.add(idx + k as usize), len as usize - idx);
            for (j, v) in vals.iter().enumerate() {
                *words.add(idx + j) = emit_word_ref(v);
            }
            st32(n2.add(SPINE_LEN), len + k);
            *slot = node_word(n2);
            true
        }
        (NK_ARRAY, Op::ArrTrim { start, count }) => {
            let len = node_len(n);
            let words = node_words(n);
            let s = (*start).min(len);
            let e = start.saturating_add(*count).min(len);
            for i in 0..s {
                word_free(*words.add(i as usize), main, true);
            }
            for i in e..len {
                word_free(*words.add(i as usize), main, true);
            }
            std::ptr::copy(words.add(s as usize), words, (e - s) as usize);
            st32(n.add(SPINE_LEN), e - s);
            true
        }
        (NK_ARRAY, Op::RemoveChild(step)) => {
            let len = node_len(n);
            if step.pos >= len {
                return true;
            }
            let words = node_words(n);
            word_free(*words.add(step.pos as usize), main, true);
            std::ptr::copy(words.add(step.pos as usize + 1), words.add(step.pos as usize), (len - step.pos - 1) as usize);
            st32(n.add(SPINE_LEN), len - 1);
            true
        }
        (NK_OBJECT, Op::RemoveChild(step)) => {
            if let Some(e) = object_find(n, step.keyid) {
                let words = node_words(n);
                let vw = *words.add(e as usize * 2 + 1);
                word_free(vw, main, true);
                keys::decr(step.keyid, main);
                *words.add(e as usize * 2) = 0;
                *words.add(e as usize * 2 + 1) = 0;
                st32(n.add(OBJECT_LIVE), ld32(n.add(OBJECT_LIVE)) - 1);
            }
            true
        }
        (NK_OBJECT, Op::ObjAdd { name, val }) => {
            let kid = keys::intern(name, bytes_no_escape(name));
            let mut n = n;
            let used = node_len(n);
            let cap = ld32(n.add(SPINE_CAP));
            if used == cap {
                n = object_rebuild(n);
            }
            let used = node_len(n);
            let words = node_words(n);
            *words.add(used as usize * 2) = word_key(kid);
            *words.add(used as usize * 2 + 1) = emit_word_ref(val);
            st32(n.add(SPINE_LEN), used + 1);
            st32(n.add(OBJECT_LIVE), ld32(n.add(OBJECT_LIVE)) + 1);
            object_index_insert(n, kid, used);
            *slot = node_word(n);
            true
        }
        (NK_TARRAY, Op::ArrInsert { index, vals }) => {
            if !vals.iter().all(|v| tarray_compatible(n, v)) {
                return false;
            }
            let len = node_len(n);
            let k = vals.len() as u32;
            let ek = *n.add(TARRAY_EKIND) as u32;
            let width = EK_WIDTH[ek as usize];
            let cap = ld32(n.add(SPINE_CAP));
            let mut n2 = n;
            if len + k > cap {
                let newcap = (len + k).max(cap + cap / 2 + 4);
                n2 = node_realloc(n, TARRAY_HDR + newcap as usize * width);
                st32(n2.add(SPINE_CAP), newcap);
            }
            let data = n2.add(TARRAY_HDR);
            let idx = (*index).min(len) as usize;
            std::ptr::copy(data.add(idx * width), data.add((idx + k as usize) * width), (len as usize - idx) * width);
            for (j, v) in vals.iter().enumerate() {
                let e = &v.ent[0];
                let p = data.add((idx + j) * width);
                if ek == EK_F64 {
                    st64(p, e.b);
                } else {
                    ek_store_int(p, ek, e.b as i64);
                }
            }
            st32(n2.add(SPINE_LEN), len + k);
            *slot = node_word(n2);
            true
        }
        (NK_TARRAY, Op::ArrTrim { start, count }) => {
            let len = node_len(n);
            let ek = *n.add(TARRAY_EKIND) as usize;
            let width = EK_WIDTH[ek];
            let s = (*start).min(len);
            let e = start.saturating_add(*count).min(len);
            let data = n.add(TARRAY_HDR);
            std::ptr::copy(data.add(s as usize * width), data, (e - s) as usize * width);
            st32(n.add(SPINE_LEN), e - s);
            true
        }
        (NK_TARRAY, Op::RemoveChild(step)) => {
            let len = node_len(n);
            if step.pos >= len {
                return true;
            }
            let ek = *n.add(TARRAY_EKIND) as usize;
            let width = EK_WIDTH[ek];
            let data = n.add(TARRAY_HDR);
            std::ptr::copy(
                data.add((step.pos as usize + 1) * width),
                data.add(step.pos as usize * width),
                (len - step.pos - 1) as usize * width,
            );
            st32(n.add(SPINE_LEN), len - 1);
            true
        }
        _ => false,
    }
}

/// A larger OBJECT node holding the live entries of `n`, in order.
unsafe fn object_rebuild(n: *mut u8) -> *mut u8 {
    let used = node_len(n);
    let live = ld32(n.add(OBJECT_LIVE));
    let newcap = (live + live / 2 + 4).max(live + 1);
    let m = alloc_object(newcap, 0, live);
    let (src, dst) = (node_words(n), node_words(m));
    let mut j = 0u32;
    for i in 0..used {
        let k = *src.add(i as usize * 2);
        if k != 0 {
            *dst.add(j as usize * 2) = k;
            *dst.add(j as usize * 2 + 1) = *src.add(i as usize * 2 + 1);
            object_index_insert(m, word_key_id(k), j);
            j += 1;
        }
    }
    st32(m.add(SPINE_LEN), j);
    // keep the document totals (only the root holds them)
    std::ptr::copy_nonoverlapping(n.add(SPINE_NODES), m.add(SPINE_NODES), 16);
    node_free(n);
    m
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Replaces the node/scalar word at `*slot` with the tape's value.
unsafe fn replace_slot(slot: *mut u64, t: &Tape) {
    let neww = emit_word_ref(t);
    let old = *slot;
    *slot = neww;
    word_free(old, keys::on_main(), true);
}

/// The child of the nested packed container at `p` that `step` names:
/// (start of its entry, start of its value).
unsafe fn pk_find(p: *const u8, step: Step) -> Option<(*const u8, *const u8)> {
    let (mut e, mut n) = (std::ptr::null(), 0);
    let mut q = pk_open(p, &mut e, &mut n);
    if pk_is_object(*p) {
        while q != e {
            let ks = q;
            let mut id = 0;
            q = varint_get(q, &mut id);
            if id == step.keyid {
                return Some((ks, q));
            }
            q = pk_skip(q);
        }
    } else {
        for i in 0..n {
            if i == step.pos {
                return Some((q, q));
            }
            q = pk_skip(q);
        }
    }
    None
}

/// A byte-level change of one packed node, checked but not yet made.
struct Splice {
    at: usize,       // offset of the first changed byte, from the node start
    old_len: usize,  // bytes replaced
    new: Buf,        // bytes written
    ancs: Small<usize, 8>, // offsets of the container headers whose size changes
    count: Option<(usize, i64)>, // container whose count changes, and by how much
    added_key: Option<u32>, // key interned for a new member: released if the splice is not made
}

/// Whether a splice stays within the size and count fields and the packed
/// caps. Nothing is changed.
unsafe fn splice_fits(node: *mut u8, sp: &Splice) -> bool {
    let (cap_bytes, cap_entries) = tape::caps();
    let delta = sp.new.len() as i64 - sp.old_len as i64;
    let root_len = ld16(node.add(1)) as i64;
    if root_len + delta > cap_bytes as i64 {
        return false;
    }
    for &off in sp.ancs.iter() {
        let h = node.add(off);
        let size = if *h & 1 == 0 { *h.add(1) as i64 } else { ld16(h.add(1)) as i64 } + delta;
        if size < 0 || size > if *h & 1 == 0 { 255 } else { 65535 } {
            return false;
        }
    }
    if let Some((off, d)) = sp.count {
        let h = node.add(off);
        let cur = if *h & 1 == 0 { *h.add(2) as i64 } else { ld16(h.add(3)) as i64 };
        let n = cur + d;
        if n < 0 || n > cap_entries as i64 || n > if *h & 1 == 0 { 255 } else { 65535 } {
            return false;
        }
    }
    true
}

/// Makes the change in place (after `splice_fits`): the node is resized, the
/// tail moved, and the size and count fields of the enclosing containers
/// updated.
unsafe fn splice_apply(slot: *mut u64, sp: &Splice) -> bool {
    let node = word_node(*slot);
    let delta = sp.new.len() as i64 - sp.old_len as i64;
    let root_len = ld16(node.add(1)) as i64;
    let new_root = root_len + delta;
    let total_old = PACKED_HDR + root_len as usize;
    let tail = sp.at + sp.old_len;
    let mut n = node;
    if delta > 0 {
        n = node_realloc(node, total_old + delta as usize);
    }
    std::ptr::copy(n.add(tail), n.add(sp.at + sp.new.len()), total_old - tail);
    std::ptr::copy_nonoverlapping(sp.new.as_ptr(), n.add(sp.at), sp.new.len());
    if delta < 0 {
        n = node_realloc(n, (total_old as i64 + delta) as usize);
    }
    st16(n.add(1), new_root as u16);
    for &off in sp.ancs.iter() {
        let h = n.add(off);
        if *h & 1 == 0 {
            *h.add(1) = (*h.add(1) as i64 + delta) as u8;
        } else {
            st16(h.add(1), (ld16(h.add(1)) as i64 + delta) as u16);
        }
    }
    if let Some((off, d)) = sp.count {
        let h = n.add(off);
        if *h & 1 == 0 {
            *h.add(2) = (*h.add(2) as i64 + d) as u8;
        } else {
            st16(h.add(3), (ld16(h.add(3)) as i64 + d) as u16);
        }
    }
    *slot = node_word(n);
    true
}

/// Plans a byte-level change for `op` at `rel` inside the packed node; None
/// if the op or the shape needs the re-emit.
unsafe fn splice_plan(node: *mut u8, rel: &[Step], op: &Op) -> Option<Splice> {
    let base = node as usize;
    let off = |p: *const u8| p as usize - base;
    let mut p = node.add(PACKED_HDR) as *const u8;
    let mut ancs: Small<usize, 8> = Small::new();
    let walk_to = |p: &mut *const u8, ancs: &mut Small<usize, 8>, rel: &[Step]| -> Option<()> {
        for s in rel {
            if !pk_is_nested(**p) {
                return None;
            }
            ancs.push(off(*p));
            *p = pk_find(*p, *s)?.1;
        }
        Some(())
    };
    match op {
        Op::Replace(t) => {
            if rel.is_empty() {
                return None;
            }
            walk_to(&mut p, &mut ancs, rel)?;
            let mut buf = Buf::new();
            encode_value(t, &mut buf)?;
            if pk_is_typed(*p) {
                return None;
            }
            Some(Splice { at: off(p), old_len: pk_skip(p) as usize - p as usize, new: buf, ancs, count: None, added_key: None })
        }
        Op::StrAppend(b) => {
            walk_to(&mut p, &mut ancs, rel)?;
            let Some(Sc::Str(s)) = scalar(&Ref::P(p)) else { return None };
            let mut v = Buf::new();
            v.extend_from_slice(s.bytes());
            v.extend_from_slice(b);
            let noesc = s.noesc && bytes_no_escape(b);
            let mut buf = Buf::new();
            buf.resize(v.len() + 3, 0);
            let end = pack_string(buf.as_mut_ptr(), &v, noesc);
            buf.truncate(end as usize - buf.as_ptr() as usize);
            Some(Splice { at: off(p), old_len: pk_skip(p) as usize - p as usize, new: buf, ancs, count: None, added_key: None })
        }
        Op::RemoveChild(step) => {
            walk_to(&mut p, &mut ancs, rel)?;
            if !pk_is_nested(*p) {
                return None;
            }
            let cont_off = off(p);
            let (ks, v) = pk_find(p, *step)?;
            ancs.push(cont_off);
            Some(Splice { at: off(ks), old_len: pk_skip(v) as usize - ks as usize, new: Buf::new(), ancs, count: Some((cont_off, -1)), added_key: None })
        }
        Op::ArrInsert { index, vals } => {
            walk_to(&mut p, &mut ancs, rel)?;
            if !pk_is_array(*p) {
                return None;
            }
            let cont_off = off(p);
            let (mut e, mut n) = (std::ptr::null(), 0);
            let mut q = pk_open(p, &mut e, &mut n);
            if *index > n {
                return None;
            }
            for _ in 0..*index {
                q = pk_skip(q);
            }
            let mut buf = Buf::new();
            for v in vals.iter() {
                let mut one = Buf::new();
                encode_value(v, &mut one)?;
                buf.extend_from_slice(&one);
            }
            ancs.push(cont_off);
            Some(Splice { at: off(q), old_len: 0, new: buf, ancs, count: Some((cont_off, vals.len() as i64)), added_key: None })
        }
        Op::ObjAdd { name, val } => {
            walk_to(&mut p, &mut ancs, rel)?;
            if !pk_is_object(*p) {
                return None;
            }
            let cont_off = off(p);
            let mut vbuf = Buf::new();
            encode_value(val, &mut vbuf)?;
            // The new member goes last, as in the re-emit.
            let id = keys::intern(name, bytes_no_escape(name));
            let mut buf = Buf::new();
            buf.resize(5 + vbuf.len(), 0);
            let klen = varint_put(buf.as_mut_ptr(), id) as usize - buf.as_ptr() as usize;
            buf.truncate(klen);
            buf.extend_from_slice(&vbuf);
            let q = pk_skip(p);
            ancs.push(cont_off);
            Some(Splice { at: off(q), old_len: 0, new: buf, ancs, count: Some((cont_off, 1)), added_key: Some(id) })
        }
        _ => None,
    }
}

/// Releases the key references of the bytes a splice removes.
unsafe fn splice_release(node: *mut u8, sp: &Splice, op: &Op) {
    let main = keys::on_main();
    let start = node.add(sp.at) as *const u8;
    match op {
        Op::RemoveChild(step) => {
            // the entry is [key] value
            let (cont_off, _) = sp.count.unwrap();
            if pk_is_object(*node.add(cont_off)) {
                keys::decr(step.keyid, main);
                let mut id = 0;
                let v = varint_get(start, &mut id);
                if pk_is_nested(*v) {
                    packed_release_keys(v, main);
                }
            } else if pk_is_nested(*start) {
                packed_release_keys(start, main);
            }
        }
        Op::Replace(_) => {
            if pk_is_nested(*start) {
                packed_release_keys(start, main);
            }
        }
        _ => {}
    }
}

/// Re-emits the PACKED node at `*slot` with an edit made at `rel` inside it.
unsafe fn packed_edit(slot: *mut u64, rel: &[Step], op: &Op, is_root: bool) {
    let node = word_node(*slot);
    if packed_inplace(node, rel, op) {
        return;
    }
    if let Some(sp) = splice_plan(node, rel, op) {
        // check first (nothing is changed or released when it declines)
        if splice_fits(node, &sp) {
            splice_release(node, &sp, op);
            // The new bytes name keys by id: the document takes its references.
            match op {
                Op::Replace(t) => take_key_refs(t),
                Op::ObjAdd { val, .. } => take_key_refs(val),
                Op::ArrInsert { vals, .. } => vals.iter().for_each(take_key_refs),
                _ => {}
            }
            if splice_apply(slot, &sp) {
                return;
            }
        } else if let Some(id) = sp.added_key {
            keys::decr(id, keys::on_main());
        }
    }
    let mut t = Tape::with_capacity(16, 64);
    copy_edit(&Ref::P(node.add(PACKED_HDR)), rel, op, &mut t);
    let neww = if is_root { emit_root_ref(&t) } else { emit_word_ref(&t) };
    word_free(*slot, keys::on_main(), true);
    *slot = neww;
}

/// Applies `op` at the target that `loc` (from `slot`) names.
unsafe fn mutate_in(slot: *mut u64, loc: &[Step], op: &Op, is_root: bool) {
    let mut slot = slot;
    let mut i = 0usize;
    loop {
        let w = *slot;
        if i == loc.len() {
            return apply_at_slot(slot, op, is_root);
        }
        if w == 0 || word_tag(w) != W_PTR {
            return;
        }
        let n = word_node(w);
        match node_kind(n) {
            NK_ARRAY => {
                if loc[i].pos >= node_len(n) {
                    return;
                }
                slot = node_words(n).add(loc[i].pos as usize);
            }
            NK_OBJECT => match object_find(n, loc[i].keyid) {
                Some(e) => slot = node_words(n).add(e as usize * 2 + 1),
                None => return,
            },
            NK_PACKED => return packed_edit(slot, &loc[i..], op, is_root && i == 0),
            NK_TARRAY => {
                // The element is not a slot. Same-kind number: write in place.
                if i + 1 == loc.len() {
                    if let Op::Replace(t) = op {
                        let ek = *n.add(TARRAY_EKIND) as u32;
                        if ek != EK_STR && ek != EK_LIT && loc[i].pos < node_len(n) {
                            let p = n.add(TARRAY_HDR + loc[i].pos as usize * EK_WIDTH[ek as usize]);
                            if t.ent.len() == 1 && typed_elem_write(p, ek, *n.add(TARRAY_SCALE) as u32, t, &t.ent[0]) {
                                return;
                            }
                        }
                    }
                }
                *slot = tarray_to_array(w);
                continue; // same i, now an ARRAY
            }
            _ => return,
        }
        i += 1;
    }
}

unsafe fn apply_at_slot(slot: *mut u64, op: &Op, is_root: bool) {
    let w = *slot;
    match op {
        Op::Replace(t) => {
            if is_root {
                let neww = emit_root_ref(t);
                word_free(w, keys::on_main(), true);
                *slot = neww;
            } else {
                replace_slot(slot, t);
            }
        }
        Op::StrAppend(b) => {
            let Some(Sc::Str(s)) = scalar(&Ref::W(w)) else { return };
            let mut v = Vec::with_capacity(s.bytes().len() + b.len());
            v.extend_from_slice(s.bytes());
            v.extend_from_slice(b);
            let noesc = s.noesc && bytes_no_escape(b);
            if word_tag(w) == W_PTR && node_kind(word_node(w)) == NK_PACKED {
                // a packed string value: re-emit the node
                let mut t = Tape::new();
                t.string(&v, noesc);
                let neww = if is_root { emit_root_ref(&t) } else { emit_word_ref(&t) };
                word_free(w, keys::on_main(), true);
                *slot = neww;
                return;
            }
            let neww = emit_text(&v, noesc, false);
            word_free(w, keys::on_main(), true);
            *slot = neww;
        }
        _ => {
            if w != 0 && word_tag(w) == W_PTR {
                match node_kind(word_node(w)) {
                    NK_PACKED => return packed_edit(slot, &[], op, is_root),
                    NK_ARRAY | NK_OBJECT | NK_TARRAY => {
                        if container_op(slot, op) {
                            return;
                        }
                        // generic: re-emit the node through a tape
                        let mut t = Tape::new();
                        copy_edit(&Ref::W(w), &[], op, &mut t);
                        let neww = if is_root { emit_root_ref(&t) } else { emit_word_ref(&t) };
                        word_free(w, keys::on_main(), true);
                        *slot = neww;
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Adds the walk of a document's nodes: (usable bytes, node count).
pub unsafe fn totals_walk(w: u64) -> (u64, u64) {
    if w == 0 || word_tag(w) != W_PTR {
        return (0, 0);
    }
    let n = word_node(w);
    let (mut b, mut c) = (crate::alloc::usable(n) as u64, 1u64);
    match node_kind(n) {
        NK_ARRAY => {
            for i in 0..node_len(n) {
                let (x, y) = totals_walk(*node_words(n).add(i as usize));
                b += x;
                c += y;
            }
        }
        NK_OBJECT => {
            for i in 0..node_len(n) {
                if *node_words(n).add(i as usize * 2) != 0 {
                    let (x, y) = totals_walk(*node_words(n).add(i as usize * 2 + 1));
                    b += x;
                    c += y;
                }
            }
        }
        _ => {}
    }
    (b, c)
}

/// Applies `op` at the value `loc` names in document `*d`. The caller has
/// resolved the locator and checked every limit: this cannot fail.
pub fn mutate(d: &mut u64, loc: &[Step], op: &Op) {
    unsafe {
        let root = *d;
        let root_spine = root != 0 && word_tag(root) == W_PTR && node_is_spine(word_node(root));
        if !root_spine {
            mutate_in(d as *mut u64, loc, op, true);
            // a typed-array root converted to a spine root needs its totals
            let r = *d;
            if r != 0 && word_tag(r) == W_PTR && node_is_spine(word_node(r)) {
                let (b, c) = totals_walk(r);
                st64(word_node(r).add(SPINE_BYTES), b);
                st64(word_node(r).add(SPINE_NODES), c);
            }
            return;
        }
        if loc.is_empty() && matches!(op, Op::Replace(_) | Op::StrAppend(_)) {
            mutate_in(d as *mut u64, loc, op, true);
            return;
        }
        let saved = take_acct();
        reset_acct();
        mutate_in(d as *mut u64, loc, op, false);
        let (bytes, nodes) = take_acct();
        crate::alloc::set_acct(saved);
        let r = *d;
        if r != 0 && word_tag(r) == W_PTR && node_is_spine(word_node(r)) {
            let rn = word_node(r);
            st64(rn.add(SPINE_BYTES), (ld64(rn.add(SPINE_BYTES)) as i64 + bytes) as u64);
            st64(rn.add(SPINE_NODES), (ld64(rn.add(SPINE_NODES)) as i64 + nodes) as u64);
        }
    }
}

/// Allocates a node from the engine (used by tests).
#[allow(dead_code)]
pub unsafe fn raw_node(n: usize) -> *mut u8 {
    node_alloc(n)
}

/// Convenience: number text -> unused marker so `num` stays linked in no-test builds.
#[allow(dead_code)]
fn _link() -> usize {
    num::DEC_SCALE_MAX as usize
}

/// Reference implementation of `mutate`: re-emits the whole document through
/// a tape. Used by tests to check the node-level fast paths.
#[doc(hidden)]
pub fn mutate_reference(d: u64, loc: &[Step], op: &Op) -> u64 {
    let mut t = Tape::new();
    copy_edit(&Ref::W(d), loc, op, &mut t);
    let nd = emit_root_ref(&t);
    doc_free(d);
    nd
}
