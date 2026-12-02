//! Emitter (json_engine.c section 5): writes the final encoding of a closed
//! tape, top-down, with one exact-size allocation per node. The close step
//! already decided, for every container, whether it fits a packed node; here
//! that decision is only read. Emitting moves each key entry's reference into
//! the document.

use crate::alloc::{node_alloc, reset_acct, take_acct};
use crate::format::*;
use crate::keys;
use crate::tape::*;

#[inline(always)]
pub unsafe fn pack_int(o: *mut u8, v: i64) -> *mut u8 {
    if (0..=PK_INT0_MAX).contains(&v) {
        *o = PK_INT0 + v as u8;
        o.add(1)
    } else if v == v as i8 as i64 {
        *o = PK_I8;
        *o.add(1) = v as u8;
        o.add(2)
    } else if v == v as i16 as i64 {
        *o = PK_I16;
        st16(o.add(1), v as u16);
        o.add(3)
    } else if v == v as i32 as i64 {
        *o = PK_I32;
        st32(o.add(1), v as u32);
        o.add(5)
    } else {
        *o = PK_I64;
        st64(o.add(1), v as u64);
        o.add(9)
    }
}

#[inline(always)]
pub unsafe fn pack_string(o: *mut u8, s: &[u8], noesc: bool) -> *mut u8 {
    let len = s.len() as u32;
    let mut o = o;
    if len <= PK_SSTR_MAX {
        *o = (if noesc { PK_SSTR_NE } else { PK_SSTR }) | len as u8;
        o = o.add(1);
    } else {
        *o = if noesc { PK_STR16_NE } else { PK_STR16 };
        st16(o.add(1), len as u16);
        o = o.add(3);
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), o, s.len());
    o.add(s.len())
}

#[inline(always)]
pub unsafe fn pack_raw(o: *mut u8, s: &[u8]) -> *mut u8 {
    let mut o = o;
    if s.len() as u32 <= PK_RAW8_MAX {
        *o = PK_RAW8;
        *o.add(1) = s.len() as u8;
        o = o.add(2);
    } else {
        *o = PK_RAW16;
        st16(o.add(1), s.len() as u16);
        o = o.add(3);
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), o, s.len());
    o.add(s.len())
}

#[inline(always)]
unsafe fn pack_header(o: *mut u8, narrow_tag: u8, wide: bool, total: u32, count: u32) -> *mut u8 {
    if wide {
        *o = narrow_tag + 1;
        st16(o.add(1), (total as usize - PK_HDR_WIDE) as u16);
        st16(o.add(3), count as u16);
        o.add(PK_HDR_WIDE)
    } else {
        *o = narrow_tag;
        *o.add(1) = (total as usize - PK_HDR_NARROW) as u8;
        *o.add(2) = count as u8;
        o.add(PK_HDR_NARROW)
    }
}

#[inline(always)]
pub unsafe fn pack_decimal(o: *mut u8, m: i64, scale: u32) -> *mut u8 {
    if scale > PK_DEC_SCALE_MAX {
        *o = PK_DECX;
        *o.add(1) = scale as u8;
        st64(o.add(2), m as u64);
        return o.add(PK_DECX_SIZE);
    }
    let size = packed_dec_size(m, scale) as usize;
    let width = size - 1;
    let lg = match width {
        1 => 0,
        2 => 1,
        4 => 2,
        _ => 3,
    };
    *o = PK_DEC + (scale as u8 - 1) * 4 + lg;
    ek_store_int(o.add(1), EK_I8 + lg as u32, m);
    o.add(size)
}

/// Raw elements of a numeric typed array from `count` entries at tape[j].
unsafe fn pack_typed_elements(mut o: *mut u8, t: &[T], mut j: usize, count: u32, ekind: u32) -> *mut u8 {
    let width = EK_WIDTH[ekind as usize];
    for _ in 0..count {
        let e = &t[j];
        if ekind == EK_F64 {
            st64(o, e.b);
        } else {
            ek_store_int(o, ekind, e.b as i64);
        }
        o = o.add(width);
        j += 1;
    }
    o
}

/// Writes the packed encoding of the value at tape[idx] and returns its end.
pub unsafe fn pack_value(t: &Tape, idx: usize, mut o: *mut u8) -> *mut u8 {
    let ent = &t.ent;
    let end = idx + ent[idx].span_of();
    let mut i = idx;
    while i < end {
        let e = &ent[i];
        match e.ty {
            T_NULL => {
                *o = PK_NULL;
                o = o.add(1);
            }
            T_FALSE => {
                *o = PK_FALSE;
                o = o.add(1);
            }
            T_TRUE => {
                *o = PK_TRUE;
                o = o.add(1);
            }
            T_INT => o = pack_int(o, e.b as i64),
            T_DBL => {
                *o = PK_F64;
                st64(o.add(1), e.b);
                o = o.add(9);
            }
            T_STR => o = pack_string(o, t.text(e), e.fl & FL_NOESC != 0),
            T_DEC => o = pack_decimal(o, e.b as i64, e.sc as u32),
            T_RAW => o = pack_raw(o, t.text(e)),
            T_KEY => o = varint_put(o, e.a),
            T_ARR if e.ek != 0 => {
                let ekind = e.ek as u32;
                let wide = e.fl & FL_WIDE != 0;
                *o = PK_TARR + ((ekind - 1) * 2) as u8 + wide as u8;
                o = o.add(1);
                if wide {
                    st16(o, e.a as u16);
                    o = o.add(2);
                } else {
                    *o = e.a as u8;
                    o = o.add(1);
                }
                if ek_is_dec(ekind) {
                    *o = e.sc;
                    o = o.add(1);
                }
                o = pack_typed_elements(o, &ent, i + 1, e.a, ekind);
                i += e.span_of();
                continue;
            }
            T_ARR => o = pack_header(o, PK_ARR8, e.fl & FL_WIDE != 0, e.psize(), e.a),
            _ => o = pack_header(o, PK_OBJ8, e.fl & FL_WIDE != 0, e.psize(), e.a),
        }
        i += 1;
    }
    o
}

// ---- Nodes ----

unsafe fn emit_packed(t: &Tape, idx: usize) -> u64 {
    let size = t.ent[idx].psize() as usize;
    let node = node_alloc(PACKED_HDR + size);
    *node = NK_PACKED;
    *node = NK_PACKED;
    st16(node.add(1), size as u16);
    let end = pack_value(t, idx, node.add(PACKED_HDR));
    debug_assert_eq!(end as usize - node as usize, PACKED_HDR + size);
    let _ = end;
    node_word(node)
}

/// A string or raw number as a spine word.
pub unsafe fn emit_text(s: &[u8], noesc: bool, rawnum: bool) -> u64 {
    let len = s.len();
    if len <= W_STR_MAX {
        let mut b = [0u8; 8];
        b[1..1 + len].copy_from_slice(s);
        let w = u64::from_le_bytes(b);
        return w
            | W_STR
            | ((len as u64) << W_STR_LEN_SHIFT)
            | if noesc { W_STR_NOESC } else { 0 }
            | if rawnum { W_STR_RAWNUM } else { 0 };
    }
    let flags = NK_STR | if noesc { STR_NOESC } else { 0 } | if rawnum { STR_RAWNUM } else { 0 };
    let node = node_alloc(str_node_size(len as u32));
    if len as u32 <= STR_SHORT_MAX {
        *node = flags;
        *node.add(1) = len as u8;
        std::ptr::copy_nonoverlapping(s.as_ptr(), node.add(STR_SHORT_HDR), len);
    } else {
        *node = flags | STR_LONG;
        st32(node.add(1), len as u32);
        std::ptr::copy_nonoverlapping(s.as_ptr(), node.add(STR_LONG_HDR), len);
    }
    node_word(node)
}

unsafe fn emit_boxed(sub: u8, bits: u64) -> u64 {
    let node = node_alloc(BOXNUM_SIZE);
    std::ptr::write_bytes(node, 0, BOXNUM_VALUE);
    *node = NK_BOXNUM;
    *node.add(1) = sub;
    st64(node.add(BOXNUM_VALUE), bits);
    node_word(node)
}

#[inline]
pub unsafe fn emit_int(v: i64) -> u64 {
    if (W_INT_MIN..=W_INT_MAX).contains(&v) {
        ((v as u64) << W_INT_SHIFT) | W_INT
    } else {
        emit_boxed(BOXNUM_INT, v as u64)
    }
}

#[inline]
pub unsafe fn emit_double(bits: u64) -> u64 {
    if bits == 0 {
        return W_PZERO;
    }
    if bits == 1 << 63 {
        return W_NZERO;
    }
    let w = (bits << 3) | (bits >> 61);
    if word_is_double(w) {
        w
    } else {
        emit_boxed(BOXNUM_DOUBLE, bits)
    }
}

#[inline]
pub unsafe fn emit_decimal(m: i64, scale: u32) -> u64 {
    if word_dec_fits(m, scale) {
        return word_dec(m, scale);
    }
    let w = emit_boxed(BOXNUM_DEC, m as u64);
    *word_node(w).add(BOXNUM_SCALE) = scale as u8;
    w
}

unsafe fn emit_scalar(t: &Tape, idx: usize) -> u64 {
    let e = &t.ent[idx];
    match e.ty {
        T_NULL => W_NULL,
        T_FALSE => W_FALSE,
        T_TRUE => W_TRUE,
        T_INT => emit_int(e.b as i64),
        T_DBL => emit_double(e.b),
        T_STR => emit_text(t.text(e), e.fl & FL_NOESC != 0, false),
        T_DEC => emit_decimal(e.b as i64, e.sc as u32),
        _ => emit_text(t.text(e), true, true),
    }
}

unsafe fn emit_typed_array(t: &Tape, idx: usize) -> u64 {
    let e = &t.ent[idx];
    let count = e.a;
    let ekind = e.ek as u32;
    let width = EK_WIDTH[ekind as usize];
    let node = node_alloc(TARRAY_HDR + count as usize * width);
    std::ptr::write_bytes(node, 0, TARRAY_HDR);
    *node = NK_TARRAY;
    *node.add(TARRAY_EKIND) = ekind as u8;
    *node.add(TARRAY_SCALE) = e.sc;
    st32(node.add(SPINE_LEN), count);
    st32(node.add(SPINE_CAP), count);
    let data = node.add(TARRAY_HDR);
    if ekind == EK_LIT {
        for c in 0..count as usize {
            *data.add(c) = t.ent[idx + 1 + c].ty; // T_NULL/FALSE/TRUE == PK_*
        }
    } else if ekind == EK_STR {
        for c in 0..count as usize {
            let s = &t.ent[idx + 1 + c];
            ek_store_string(data.add(c * EK_STR_SIZE), t.text(s), s.fl & FL_NOESC != 0);
        }
    } else {
        pack_typed_elements(data, &t.ent, idx + 1, count, ekind);
    }
    node_word(node)
}

#[inline]
pub unsafe fn ek_store_string(p: *mut u8, s: &[u8], noesc: bool) {
    std::ptr::write_bytes(p, 0, EK_STR_SIZE);
    *p = s.len() as u8 | if noesc { EK_STR_NOESC } else { 0 };
    std::ptr::copy_nonoverlapping(s.as_ptr(), p.add(1), s.len());
}

pub unsafe fn object_index_insert(node: *mut u8, keyid: u32, entry: u32) {
    let index = object_index(node);
    let width = *node.add(OBJECT_IDXW) as u32;
    let lg = *node.add(OBJECT_LG) as u32;
    let mask = (1u32 << lg) - 1;
    let mut x = object_home(keyid, lg);
    while object_index_get(index, width, x) != OBJECT_NO_ENTRY {
        x = (x + 1) & mask;
    }
    object_index_set(index, width, x, entry);
}

/// An OBJECT node with room for `cap` entries, `used` of them in use.
pub unsafe fn alloc_object(cap: u32, used: u32, live: u32) -> *mut u8 {
    let lg = object_index_lg(cap);
    let width = object_index_width(cap);
    let node = node_alloc(object_node_size(cap));
    std::ptr::write_bytes(node, 0, SPINE_HDR);
    *node = NK_OBJECT;
    *node.add(OBJECT_IDXW) = width as u8;
    *node.add(OBJECT_LG) = lg as u8;
    st32(node.add(SPINE_LEN), used);
    st32(node.add(SPINE_CAP), cap);
    st32(node.add(OBJECT_LIVE), live);
    std::ptr::write_bytes(node.add(SPINE_HDR + cap as usize * OBJECT_ENTRY), 0xFF, (1usize << lg) * width as usize);
    node
}

/// An empty ARRAY or OBJECT node sized for `count` children, length set.
pub unsafe fn new_spine_node(is_obj: bool, count: u32) -> *mut u8 {
    if is_obj {
        return alloc_object(count, count, count);
    }
    let node = node_alloc(SPINE_HDR + count as usize * 8);
    std::ptr::write_bytes(node, 0, SPINE_HDR);
    *node = NK_ARRAY;
    st32(node.add(SPINE_LEN), count);
    st32(node.add(SPINE_CAP), count);
    node
}

#[inline]
fn needs_spine(t: &Tape, idx: usize) -> bool {
    let e = &t.ent[idx];
    e.is_container() && !e.fits() && e.ek == 0
}

/// Emits a value that is a single word or a single node.
unsafe fn emit_leaf(t: &Tape, idx: usize) -> u64 {
    let e = &t.ent[idx];
    if !e.is_container() {
        return emit_scalar(t, idx);
    }
    if e.fits() {
        return emit_packed(t, idx);
    }
    emit_typed_array(t, idx)
}

struct EFrame {
    node: *mut u8,
    i: usize,
    end: usize,
    n: u32,
}

/// Emits a container that does not fit the caps: ARRAY and OBJECT nodes whose
/// children are words, packed nodes, typed arrays or further spine nodes.
unsafe fn emit_spine(t: &Tape, root_idx: usize) -> u64 {
    let root = new_spine_node(t.ent[root_idx].ty == T_OBJ, t.ent[root_idx].a);
    let mut stack: Vec<EFrame> = Vec::with_capacity(16);
    stack.push(EFrame { node: root, i: root_idx + 1, end: root_idx + t.ent[root_idx].span_of(), n: 0 });
    while let Some(f) = stack.last_mut() {
        if f.i == f.end {
            stack.pop();
            continue;
        }
        let node = f.node;
        let is_obj = node_kind(node) == NK_OBJECT;
        let mut keyid = 0;
        if is_obj {
            keyid = t.ent[f.i].a;
            f.i += 1;
        }
        let vi = f.i;
        let n = f.n;
        f.n += 1;
        f.i += t.ent[vi].span_of();
        let child = if needs_spine(t, vi) { new_spine_node(t.ent[vi].ty == T_OBJ, t.ent[vi].a) } else { std::ptr::null_mut() };
        let w = if !child.is_null() { node_word(child) } else { emit_leaf(t, vi) };
        if is_obj {
            *node_words(node).add(n as usize * 2) = word_key(keyid);
            *node_words(node).add(n as usize * 2 + 1) = w;
            object_index_insert(node, keyid, n);
        } else {
            *node_words(node).add(n as usize) = w;
        }
        if !child.is_null() {
            stack.push(EFrame { node: child, i: vi + 1, end: vi + t.ent[vi].span_of(), n: 0 });
        }
    }
    node_word(root)
}

/// Emits the whole tape as a document word. For a spine root the node count
/// and byte count are stored in the root.
pub fn emit_root(t: Tape) -> u64 {
    unsafe {
        let w;
        if !needs_spine(&t, 0) {
            w = emit_leaf(&t, 0);
        } else {
            let saved = take_acct();
            reset_acct();
            w = emit_spine(&t, 0);
            let (bytes, nodes) = take_acct();
            st64(word_node(w).add(SPINE_NODES), nodes as u64);
            st64(word_node(w).add(SPINE_BYTES), bytes as u64);
            crate::alloc::set_acct(saved);
        }
        finish_emit(t);
        w
    }
}

/// Emits the value at tape[0] as a word to be stored in a spine slot (no
/// totals are written; the caller adjusts the root's totals by the accumulator).
pub fn emit_word(t: Tape) -> u64 {
    unsafe {
        let w = if needs_spine(&t, 0) { emit_spine(&t, 0) } else { emit_leaf(&t, 0) };
        finish_emit(t);
        w
    }
}

/// Emits a value from a tape the caller keeps: the document takes its own
/// reference on every key. For a slot inside a spine node.
pub fn emit_word_ref(t: &Tape) -> u64 {
    for e in &t.ent {
        if e.ty == T_KEY {
            keys::incr(e.a);
        }
    }
    unsafe { if needs_spine(t, 0) { emit_spine(t, 0) } else { emit_leaf(t, 0) } }
}

/// Like `emit_root` but from a tape the caller keeps.
pub fn emit_root_ref(t: &Tape) -> u64 {
    for e in &t.ent {
        if e.ty == T_KEY {
            keys::incr(e.a);
        }
    }
    unsafe {
        if !needs_spine(t, 0) {
            emit_leaf(t, 0)
        } else {
            let saved = crate::alloc::take_acct();
            reset_acct();
            let w = emit_spine(t, 0);
            let (bytes, nodes) = take_acct();
            st64(word_node(w).add(SPINE_NODES), nodes as u64);
            st64(word_node(w).add(SPINE_BYTES), bytes as u64);
            crate::alloc::set_acct(saved);
            w
        }
    }
}

fn finish_emit(t: Tape) {
    // Every key reference moved into the document: forget them without releasing.
    // Clearing the entries drops no reference, and the buffers go back to the pool.
    let mut t = t;
    t.ent.clear();
    let _ = keys::on_main;
}

/// Estimated bytes a tape would add to a document (size-limit checks).
pub fn size_estimate(t: &Tape) -> usize {
    let e = &t.ent[0];
    if !e.is_container() {
        return t.packed_size(0).min(1 << 30) as usize;
    }
    if e.fits() {
        PACKED_HDR + e.psize() as usize
    } else {
        // rough: packed total of the children
        (t.ent.len() * 8).max(64)
    }
}
