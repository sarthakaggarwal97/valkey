//! Reading a document in place (json_engine.c section 6), the serialiser
//! (section 8), and whole-document queries and frees (sections 9 and 10).
//! Nothing here allocates per matched value: a `Ref` is a pointer or a word.

use crate::alloc;
use crate::format::*;
use crate::keys;
use crate::num;

/// A reference to one value inside a document. Valid until the document is
/// changed or freed.
#[derive(Clone, Copy, Debug)]
pub enum Ref {
    /// A spine word (or the document word itself).
    W(u64),
    /// A packed value.
    P(*const u8),
    /// Element i of a heap typed array node.
    TE(*const u8, u32),
    /// Element of a packed typed array: pointer, element kind, scale.
    PE(*const u8, u8, u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JT {
    Null,
    False,
    True,
    Int,
    Num,
    Str,
    Arr,
    Obj,
}

/// Bytes of a string or raw number: inline in a word, or in a node.
#[derive(Clone, Copy)]
pub struct Txt {
    inl: [u8; 8],
    p: *const u8,
    len: u32,
    pub noesc: bool,
}
impl Txt {
    #[inline]
    pub fn bytes(&self) -> &[u8] {
        if self.p.is_null() {
            &self.inl[1..1 + self.len as usize]
        } else {
            unsafe { std::slice::from_raw_parts(self.p, self.len as usize) }
        }
    }
    fn ptr(s: &[u8], noesc: bool) -> Txt {
        Txt { inl: [0; 8], p: s.as_ptr(), len: s.len() as u32, noesc }
    }
}

#[derive(Clone, Copy)]
pub enum Sc {
    Null,
    False,
    True,
    Int(i64),
    Dbl(u64),
    Dec(i64, u32),
    Raw(Txt),
    Str(Txt),
}

/// A container, by representation.
#[derive(Clone, Copy)]
pub enum Cont {
    PArr(*const u8),
    PObj(*const u8),
    PTyped(*const u8),
    SArr(*const u8),
    SObj(*const u8),
    TArr(*const u8),
}

#[inline]
pub fn doc_root(d: u64) -> Ref {
    Ref::W(d)
}

#[inline(always)]
unsafe fn word_is_node(w: u64) -> bool {
    w != 0 && word_tag(w) == W_PTR
}

/// Reads the scalar form of a packed tag at p. Containers are not scalars.
#[inline]
unsafe fn packed_scalar(p: *const u8) -> Option<Sc> {
    let tag = *p;
    Some(match tag {
        PK_NULL => Sc::Null,
        PK_FALSE => Sc::False,
        PK_TRUE => Sc::True,
        PK_I8..=PK_I64 => Sc::Int(pk_int(p)),
        PK_F64 => Sc::Dbl(ld64(p.add(1))),
        PK_STR16 | PK_STR16_NE => Sc::Str(Txt::ptr(pk_text(p), tag == PK_STR16_NE)),
        PK_INT0..=0x3F => Sc::Int((tag - PK_INT0) as i64),
        PK_SSTR..=0x7F => Sc::Str(Txt::ptr(pk_text(p), false)),
        PK_SSTR_NE..=0xBF => Sc::Str(Txt::ptr(pk_text(p), true)),
        PK_DEC..=0xFB | PK_DECX => {
            let mut s = 0;
            let m = pk_decimal(p, &mut s);
            Sc::Dec(m, s)
        }
        PK_RAW8 | PK_RAW16 => Sc::Raw(Txt::ptr(pk_text(p), true)),
        _ => return None, // containers
    })
}

#[inline]
unsafe fn typed_elem_scalar(p: *const u8, ek: u32, scale: u32) -> Sc {
    if ek == EK_F64 {
        Sc::Dbl(ld64(p))
    } else if ek_is_dec(ek) {
        Sc::Dec(ek_int(p, ek), scale)
    } else {
        Sc::Int(ek_int(p, ek))
    }
}

unsafe fn tarray_elem_scalar(n: *const u8, i: u32) -> Sc {
    let ek = *n.add(TARRAY_EKIND) as u32;
    let base = n.add(TARRAY_HDR);
    match ek {
        EK_STR => {
            let e = base.add(i as usize * EK_STR_SIZE);
            let b = *e;
            Sc::Str(Txt::ptr(std::slice::from_raw_parts(e.add(1), (b & 0x0F) as usize), b & EK_STR_NOESC != 0))
        }
        EK_LIT => match *base.add(i as usize) {
            PK_NULL => Sc::Null,
            PK_FALSE => Sc::False,
            _ => Sc::True,
        },
        _ => typed_elem_scalar(base.add(i as usize * EK_WIDTH[ek as usize]), ek, *n.add(TARRAY_SCALE) as u32),
    }
}

/// The scalar a reference holds, or None for a container.
#[inline]
pub fn scalar(r: &Ref) -> Option<Sc> {
    unsafe {
        match *r {
            Ref::P(p) => packed_scalar(p),
            Ref::PE(p, ek, sc) => Some(typed_elem_scalar(p, ek as u32, sc as u32)),
            Ref::TE(n, i) => Some(tarray_elem_scalar(n, i)),
            Ref::W(w) => {
                if word_is_node(w) {
                    let n = word_node(w);
                    return match node_kind(n) {
                        NK_STR => {
                            let t = Txt::ptr(str_node_bytes(n), *n & STR_NOESC != 0);
                            Some(if *n & STR_RAWNUM != 0 { Sc::Raw(t) } else { Sc::Str(t) })
                        }
                        NK_BOXNUM => {
                            let v = ld64(n.add(BOXNUM_VALUE));
                            Some(match *n.add(1) {
                                BOXNUM_INT => Sc::Int(v as i64),
                                BOXNUM_DOUBLE => Sc::Dbl(v),
                                _ => Sc::Dec(v as i64, *n.add(BOXNUM_SCALE) as u32),
                            })
                        }
                        NK_PACKED => packed_scalar(n.add(PACKED_HDR)),
                        _ => None,
                    };
                }
                match word_tag(w) {
                    W_INT => Some(Sc::Int((w as i64) >> W_INT_SHIFT)),
                    1 | 5 => Some(Sc::Dbl(word_double(w))),
                    W_DEC_POS | W_DEC_NEG => {
                        let mut s = 0;
                        let m = word_decimal(w, &mut s);
                        Some(Sc::Dec(m, s))
                    }
                    W_STR => {
                        let len = word_str_len(w);
                        let mut t = Txt { inl: w.to_le_bytes(), p: std::ptr::null(), len: len as u32, noesc: w & W_STR_NOESC != 0 };
                        t.inl[0] = 0;
                        Some(if w & W_STR_RAWNUM != 0 { Sc::Raw(t) } else { Sc::Str(t) })
                    }
                    _ => Some(match w & W_SPECIAL_MASK {
                        W_NULL => Sc::Null,
                        W_FALSE => Sc::False,
                        W_TRUE => Sc::True,
                        W_PZERO => Sc::Dbl(0),
                        _ => Sc::Dbl(1 << 63),
                    }),
                }
            }
        }
    }
}

/// The container a reference names, if it is one.
#[inline]
pub fn cont(r: &Ref) -> Option<Cont> {
    unsafe {
        match *r {
            Ref::P(p) => packed_cont(p),
            Ref::W(w) => {
                if !word_is_node(w) {
                    return None;
                }
                let n = word_node(w);
                match node_kind(n) {
                    NK_ARRAY => Some(Cont::SArr(n)),
                    NK_OBJECT => Some(Cont::SObj(n)),
                    NK_TARRAY => Some(Cont::TArr(n)),
                    NK_PACKED => packed_cont(n.add(PACKED_HDR)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

#[inline]
unsafe fn packed_cont(p: *const u8) -> Option<Cont> {
    let t = *p;
    if pk_is_array(t) {
        Some(Cont::PArr(p))
    } else if pk_is_object(t) {
        Some(Cont::PObj(p))
    } else if pk_is_typed(t) {
        Some(Cont::PTyped(p))
    } else {
        None
    }
}

#[inline]
pub fn jtype(r: &Ref) -> JT {
    if let Some(c) = cont(r) {
        return match c {
            Cont::PObj(_) | Cont::SObj(_) => JT::Obj,
            _ => JT::Arr,
        };
    }
    match scalar(r).unwrap() {
        Sc::Null => JT::Null,
        Sc::False => JT::False,
        Sc::True => JT::True,
        Sc::Int(_) => JT::Int,
        Sc::Dbl(_) | Sc::Dec(..) | Sc::Raw(_) => JT::Num,
        Sc::Str(_) => JT::Str,
    }
}

pub fn count(c: &Cont) -> u32 {
    unsafe {
        match *c {
            Cont::PArr(p) | Cont::PObj(p) => {
                let (mut e, mut n) = (std::ptr::null(), 0);
                pk_open(p, &mut e, &mut n);
                n
            }
            Cont::PTyped(p) => {
                let (mut ek, mut n, mut sc) = (0, 0, 0);
                pk_typed_open(p, &mut ek, &mut n, &mut sc);
                n
            }
            Cont::SArr(n) | Cont::TArr(n) => node_len(n),
            Cont::SObj(n) => ld32(n.add(OBJECT_LIVE)),
        }
    }
}

pub fn is_object(c: &Cont) -> bool {
    matches!(c, Cont::PObj(_) | Cont::SObj(_))
}

/// Child iterator in document order. `next` yields (key id or 0, child).
pub enum Iter {
    Packed { p: *const u8, end: *const u8, is_obj: bool },
    Typed { p: *const u8, ek: u8, sc: u8, i: u32, n: u32 },
    SArr { w: *const u64, i: u32, n: u32 },
    SObj { w: *const u64, i: u32, n: u32 },
    TArr { node: *const u8, i: u32, n: u32 },
}

pub fn iter(c: &Cont) -> Iter {
    unsafe {
        match *c {
            Cont::PArr(p) | Cont::PObj(p) => {
                let (mut e, mut n) = (std::ptr::null(), 0);
                let first = pk_open(p, &mut e, &mut n);
                Iter::Packed { p: first, end: e, is_obj: pk_is_object(*p) }
            }
            Cont::PTyped(p) => {
                let (mut ek, mut n, mut sc) = (0, 0, 0);
                let q = pk_typed_open(p, &mut ek, &mut n, &mut sc);
                Iter::Typed { p: q, ek: ek as u8, sc, i: 0, n }
            }
            Cont::SArr(n) => Iter::SArr { w: node_words(n), i: 0, n: node_len(n) },
            Cont::SObj(n) => Iter::SObj { w: node_words(n), i: 0, n: node_len(n) },
            Cont::TArr(n) => Iter::TArr { node: n, i: 0, n: node_len(n) },
        }
    }
}

impl Iterator for Iter {
    type Item = (u32, Ref);
    #[inline]
    fn next(&mut self) -> Option<(u32, Ref)> {
        unsafe {
            match self {
                Iter::Packed { p, end, is_obj } => {
                    if *p == *end {
                        return None;
                    }
                    let mut id = 0;
                    if *is_obj {
                        *p = varint_get(*p, &mut id);
                    }
                    let v = *p;
                    *p = pk_skip(v);
                    Some((id, Ref::P(v)))
                }
                Iter::Typed { p, ek, sc, i, n } => {
                    if *i == *n {
                        return None;
                    }
                    let r = Ref::PE(*p, *ek, *sc);
                    *p = p.add(EK_WIDTH[*ek as usize]);
                    *i += 1;
                    Some((0, r))
                }
                Iter::SArr { w, i, n } => {
                    if *i == *n {
                        return None;
                    }
                    let r = Ref::W(*w.add(*i as usize));
                    *i += 1;
                    Some((0, r))
                }
                Iter::SObj { w, i, n } => {
                    while *i < *n {
                        let k = *w.add(*i as usize * 2);
                        let v = *w.add(*i as usize * 2 + 1);
                        *i += 1;
                        if k != 0 {
                            return Some((word_key_id(k), Ref::W(v)));
                        }
                    }
                    None
                }
                Iter::TArr { node, i, n } => {
                    if *i == *n {
                        return None;
                    }
                    let r = Ref::TE(*node, *i);
                    *i += 1;
                    Some((0, r))
                }
            }
        }
    }
}

/// Element `index` of an array container.
pub fn array_get(c: &Cont, index: u32) -> Option<Ref> {
    unsafe {
        match *c {
            Cont::PArr(p) => {
                let (mut e, mut n) = (std::ptr::null(), 0);
                let mut q = pk_open(p, &mut e, &mut n);
                if index >= n {
                    return None;
                }
                for _ in 0..index {
                    q = pk_skip(q);
                }
                Some(Ref::P(q))
            }
            Cont::PTyped(p) => {
                let (mut ek, mut n, mut sc) = (0, 0, 0);
                let q = pk_typed_open(p, &mut ek, &mut n, &mut sc);
                if index >= n {
                    return None;
                }
                Some(Ref::PE(q.add(index as usize * EK_WIDTH[ek as usize]), ek as u8, sc))
            }
            Cont::SArr(n) => {
                if index >= node_len(n) {
                    return None;
                }
                Some(Ref::W(*node_words(n).add(index as usize)))
            }
            Cont::TArr(n) => {
                if index >= node_len(n) {
                    return None;
                }
                Some(Ref::TE(n, index))
            }
            _ => None,
        }
    }
}

/// Member of an object container by key id.
pub fn object_get(c: &Cont, keyid: u32) -> Option<Ref> {
    unsafe {
        match *c {
            Cont::PObj(p) => {
                let (mut e, mut n) = (std::ptr::null(), 0);
                let mut q = pk_open(p, &mut e, &mut n);
                while q != e {
                    let mut id = 0;
                    q = varint_get(q, &mut id);
                    if id == keyid {
                        return Some(Ref::P(q));
                    }
                    q = pk_skip(q);
                }
                None
            }
            Cont::SObj(n) => object_find(n, keyid).map(|e| Ref::W(*node_words(n).add(e as usize * 2 + 1))),
            _ => None,
        }
    }
}

/// Entry number of a key in a spine OBJECT.
pub unsafe fn object_find(n: *const u8, keyid: u32) -> Option<u32> {
    let index = object_index(n);
    let width = *n.add(OBJECT_IDXW) as u32;
    let lg = *n.add(OBJECT_LG) as u32;
    let mask = (1u32 << lg) - 1;
    let mut x = object_home(keyid, lg);
    let words = node_words(n);
    loop {
        let e = object_index_get(index, width, x);
        if e == OBJECT_NO_ENTRY {
            return None;
        }
        if *words.add(e as usize * 2) == word_key(keyid) {
            return Some(e);
        }
        x = (x + 1) & mask;
    }
}

// ---------------------------------------------------------------------------
// Serialiser
// ---------------------------------------------------------------------------

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Appends `s` escaped as the module's writer does: control characters,
/// quote and backslash only; '/', 0x7F and bytes of 0x80 and above are copied.
pub fn escape_into(s: &[u8], out: &mut Vec<u8>) {
    let mut start = 0;
    for (i, &c) in s.iter().enumerate() {
        let esc = if c >= 0x20 {
            if c == b'"' || c == b'\\' {
                c
            } else {
                continue;
            }
        } else {
            match c {
                8 => b'b',
                9 => b't',
                10 => b'n',
                12 => b'f',
                13 => b'r',
                _ => b'u',
            }
        };
        out.extend_from_slice(&s[start..i]);
        start = i + 1;
        out.push(b'\\');
        out.push(esc);
        if esc == b'u' {
            out.extend_from_slice(b"00");
            out.push(HEX[(c >> 4) as usize]);
            out.push(HEX[(c & 15) as usize]);
        }
    }
    out.extend_from_slice(&s[start..]);
}

#[inline]
pub fn write_quoted(s: &[u8], noesc: bool, out: &mut Vec<u8>) {
    out.push(b'"');
    if noesc {
        out.extend_from_slice(s);
    } else {
        escape_into(s, out);
    }
    out.push(b'"');
}

/// INDENT / NEWLINE / SPACE of JSON.GET.
#[derive(Default, Clone)]
pub struct Fmt {
    pub indent: Vec<u8>,
    pub newline: Vec<u8>,
    pub space: Vec<u8>,
}

#[inline]
fn nl(out: &mut Vec<u8>, f: &Fmt, level: u32) {
    out.extend_from_slice(&f.newline);
    for _ in 0..level {
        out.extend_from_slice(&f.indent);
    }
}

/// Number text of a scalar (Int/Dbl/Dec/Raw).
#[inline]
pub fn write_num(s: &Sc, out: &mut Vec<u8>) {
    match *s {
        Sc::Int(v) => num::print_i64(v, out),
        Sc::Dbl(b) => num::print_f64(f64::from_bits(b), out),
        Sc::Dec(m, sc) => num::print_dec(m, sc, out),
        Sc::Raw(t) => out.extend_from_slice(t.bytes()),
        _ => {}
    }
}

#[inline]
pub fn write_scalar(s: &Sc, out: &mut Vec<u8>) {
    match s {
        Sc::Null => out.extend_from_slice(b"null"),
        Sc::False => out.extend_from_slice(b"false"),
        Sc::True => out.extend_from_slice(b"true"),
        Sc::Str(t) => write_quoted(t.bytes(), t.noesc, out),
        n => write_num(n, out),
    }
}

/// Appends the JSON text of a value. `level` is the indent level it starts at.
pub fn serialize(r: &Ref, fmt: Option<&Fmt>, level: u32, out: &mut Vec<u8>) {
    if fmt.is_none() {
        return unsafe { ser_fast(r, out) };
    }
    if let Some(s) = scalar(r) {
        write_scalar(&s, out);
        return;
    }
    let c = cont(r).unwrap();
    ser_cont(&c, fmt, level, out);
}

// ---- compact serialiser: walks the encodings directly ----

/// Appends bytes that are usually short.
#[inline(always)]
fn put_bytes(s: &[u8], out: &mut Vec<u8>) {
    let n = s.len();
    out.reserve(n);
    unsafe {
        copy_short(s.as_ptr(), out.as_mut_ptr().add(out.len()), n);
        out.set_len(out.len() + n);
    }
}

#[inline(always)]
fn put_str(s: &[u8], noesc: bool, out: &mut Vec<u8>) {
    if noesc {
        let n = s.len();
        out.reserve(n + 2);
        unsafe {
            let d = out.as_mut_ptr().add(out.len());
            *d = b'"';
            copy_short(s.as_ptr(), d.add(1), n);
            *d.add(n + 1) = b'"';
            out.set_len(out.len() + n + 2);
        }
    } else {
        write_quoted(s, false, out);
    }
}

unsafe fn ser_fast(r: &Ref, out: &mut Vec<u8>) {
    match *r {
        Ref::P(p) => {
            ser_packed(p, out);
        }
        Ref::W(w) => ser_word(w, out),
        _ => write_scalar(&scalar(r).unwrap(), out),
    }
}

unsafe fn ser_word(w: u64, out: &mut Vec<u8>) {
    if w != 0 && word_tag(w) == W_PTR {
        let n = word_node(w);
        match node_kind(n) {
            NK_PACKED => {
                ser_packed(n.add(PACKED_HDR), out);
            }
            NK_ARRAY => {
                out.push(b'[');
                let len = node_len(n) as usize;
                let words = node_words(n);
                for i in 0..len {
                    if i > 0 {
                        out.push(b',');
                    }
                    ser_word(*words.add(i), out);
                }
                out.push(b']');
            }
            NK_OBJECT => {
                out.push(b'{');
                let len = node_len(n) as usize;
                let words = node_words(n);
                let mut first = true;
                for i in 0..len {
                    let k = *words.add(i * 2);
                    if k == 0 {
                        continue;
                    }
                    if !first {
                        out.push(b',');
                    }
                    first = false;
                    put_bytes(keys::ser(word_key_id(k)), out);
                    ser_word(*words.add(i * 2 + 1), out);
                }
                out.push(b'}');
            }
            NK_TARRAY => ser_tarray(n, out),
            NK_STR => {
                let b = str_node_bytes(n);
                if *n & STR_RAWNUM != 0 {
                    put_bytes(b, out);
                } else {
                    put_str(b, *n & STR_NOESC != 0, out);
                }
            }
            NK_BOXNUM => {
                let v = ld64(n.add(BOXNUM_VALUE));
                match *n.add(1) {
                    BOXNUM_INT => num::print_i64(v as i64, out),
                    BOXNUM_DOUBLE => write_scalar(&Sc::Dbl(v), out),
                    _ => num::print_dec(v as i64, *n.add(BOXNUM_SCALE) as u32, out),
                }
            }
            _ => write_scalar(&scalar(&Ref::W(w)).unwrap(), out),
        }
        return;
    }
    match word_tag(w) {
        W_INT => num::print_i64((w as i64) >> W_INT_SHIFT, out),
        W_DEC_POS | W_DEC_NEG => {
            let mut s = 0;
            let m = word_decimal(w, &mut s);
            num::print_dec(m, s, out);
        }
        _ => write_scalar(&scalar(&Ref::W(w)).unwrap(), out),
    }
}

unsafe fn ser_tarray(n: *const u8, out: &mut Vec<u8>) {
    let ek = *n.add(TARRAY_EKIND) as u32;
    let len = node_len(n) as usize;
    let data = n.add(TARRAY_HDR);
    out.push(b'[');
    if ek == EK_STR || ek == EK_LIT || len == 0 {
        for i in 0..len {
            if i > 0 {
                out.push(b',');
            }
            write_scalar(&tarray_elem_scalar(n, i as u32), out);
        }
    } else {
        ser_typed_elems(data, ek, *n.add(TARRAY_SCALE) as u32, len, out);
    }
    out.push(b']');
}

unsafe fn ser_typed_elems(mut p: *const u8, ek: u32, scale: u32, len: usize, out: &mut Vec<u8>) {
    let width = EK_WIDTH[ek as usize];
    out.reserve(len * 6);
    for i in 0..len {
        if i > 0 {
            out.push(b',');
        }
        if ek == EK_F64 {
            num::print_f64(f64::from_bits(ld64(p)), out);
        } else if ek_is_dec(ek) {
            num::print_dec(ek_int(p, ek), scale, out);
        } else {
            num::print_i64(ek_int(p, ek), out);
        }
        p = p.add(width);
    }
}

/// Writes the packed value at p and returns the byte after it.
unsafe fn ser_packed(p: *const u8, out: &mut Vec<u8>) -> *const u8 {
    let tag = *p;
    match tag {
        PK_NULL => {
            out.extend_from_slice(b"null");
            p.add(1)
        }
        PK_FALSE => {
            out.extend_from_slice(b"false");
            p.add(1)
        }
        PK_TRUE => {
            out.extend_from_slice(b"true");
            p.add(1)
        }
        PK_ARR8 | PK_ARR16 | PK_OBJ8 | PK_OBJ16 => {
            let obj = pk_is_object(tag);
            let (mut e, mut n) = (std::ptr::null(), 0);
            let mut q = pk_open(p, &mut e, &mut n);
            out.push(if obj { b'{' } else { b'[' });
            let mut first = true;
            while q != e {
                if !first {
                    out.push(b',');
                }
                first = false;
                if obj {
                    let mut id = 0;
                    q = varint_get(q, &mut id);
                    put_bytes(keys::ser(id), out);
                }
                q = ser_packed(q, out);
            }
            out.push(if obj { b'}' } else { b']' });
            e
        }
        t if pk_is_typed(t) => {
            let (mut ek, mut n, mut sc) = (0, 0, 0);
            let q = pk_typed_open(p, &mut ek, &mut n, &mut sc);
            out.push(b'[');
            ser_typed_elems(q, ek, sc as u32, n as usize, out);
            out.push(b']');
            q.add(n as usize * EK_WIDTH[ek as usize])
        }
        t if (PK_INT0..PK_SSTR).contains(&t) => {
            num::print_i64((t - PK_INT0) as i64, out);
            p.add(1)
        }
        t if (PK_I8..=PK_I64).contains(&t) => {
            num::print_i64(pk_int(p), out);
            pk_skip(p)
        }
        PK_F64 => {
            num::print_f64(f64::from_bits(ld64(p.add(1))), out);
            p.add(9)
        }
        t if pk_is_string(t) => {
            let noesc = (PK_SSTR_NE..PK_DEC).contains(&t) || t == PK_STR16_NE;
            put_str(pk_text(p), noesc, out);
            pk_skip(p)
        }
        _ => {
            let s = packed_scalar(p).unwrap();
            write_scalar(&s, out);
            pk_skip(p)
        }
    }
}

fn ser_cont(c: &Cont, fmt: Option<&Fmt>, level: u32, out: &mut Vec<u8>) {
    let is_obj = is_object(c);
    let n = count(c);
    out.push(if is_obj { b'{' } else { b'[' });
    if n == 0 {
        out.push(if is_obj { b'}' } else { b']' });
        return;
    }
    let mut first = true;
    // Fast path: packed typed arrays without formatting.
    for (id, child) in iter(c) {
        if !first {
            out.push(b',');
        }
        first = false;
        if let Some(f) = fmt {
            nl(out, f, level + 1);
        }
        if is_obj {
            out.extend_from_slice(keys::ser(id));
            if let Some(f) = fmt {
                out.extend_from_slice(&f.space);
            }
        }
        match scalar(&child) {
            Some(s) => write_scalar(&s, out),
            None => ser_cont(&cont(&child).unwrap(), fmt, level + 1, out),
        }
    }
    if let Some(f) = fmt {
        nl(out, f, level);
    }
    out.push(if is_obj { b'}' } else { b']' });
}

/// A cheap size estimate for reserving the output buffer.
pub fn serialize_size_hint(r: &Ref) -> usize {
    unsafe {
        match *r {
            Ref::W(w) if word_is_node(w) => {
                let n = word_node(w);
                match node_kind(n) {
                    NK_PACKED => (ld16(n.add(1)) as usize) * 2 + 16,
                    NK_ARRAY | NK_OBJECT => match ld64(n.add(SPINE_BYTES)) as usize {
                        0 => 256,
                        b => b * 2,
                    },
                    NK_TARRAY => node_len(n) as usize * 10 + 16,
                    _ => 64,
                }
            }
            _ => 64,
        }
    }
}

// ---------------------------------------------------------------------------
// Whole-value queries
// ---------------------------------------------------------------------------

/// Deep equality as JSON.ARRINDEX defines it.
pub fn refs_equal(a: &Ref, b: &Ref) -> bool {
    match (scalar(a), scalar(b)) {
        (Some(x), Some(y)) => scalar_eq(&x, &y),
        (None, None) => {
            let (ca, cb) = (cont(a).unwrap(), cont(b).unwrap());
            if is_object(&ca) != is_object(&cb) || count(&ca) != count(&cb) {
                return false;
            }
            if is_object(&ca) {
                for (id, v) in iter(&ca) {
                    match object_get(&cb, id) {
                        Some(w) if refs_equal(&v, &w) => {}
                        _ => return false,
                    }
                }
                true
            } else {
                iter(&ca).zip(iter(&cb)).all(|((_, x), (_, y))| refs_equal(&x, &y))
            }
        }
        _ => false,
    }
}

pub fn scalar_to_f64(s: &Sc) -> Option<f64> {
    Some(match *s {
        Sc::Int(v) => v as f64,
        Sc::Dbl(b) => f64::from_bits(b),
        Sc::Dec(m, sc) => num::dec_to_f64(m, sc),
        Sc::Raw(t) => num::parse_f64(t.bytes()),
        _ => return None,
    })
}

pub fn scalar_eq(x: &Sc, y: &Sc) -> bool {
    match (x, y) {
        (Sc::Null, Sc::Null) | (Sc::True, Sc::True) | (Sc::False, Sc::False) => true,
        (Sc::Str(a), Sc::Str(b)) => a.bytes() == b.bytes(),
        (Sc::Int(a), Sc::Int(b)) => a == b,
        (a, b) => match (scalar_to_f64(a), scalar_to_f64(b)) {
            (Some(p), Some(q)) => p == q,
            _ => false,
        },
    }
}

/// Number of values below and including this one (JSON.DEBUG FIELDS style).
pub fn fields(r: &Ref) -> u64 {
    match cont(r) {
        None => 1,
        Some(c) => 1 + iter(&c).map(|(_, v)| fields(&v)).sum::<u64>(),
    }
}

// ---------------------------------------------------------------------------
// Whole-document operations
// ---------------------------------------------------------------------------

/// Allocator bytes held by the document, O(1).
pub fn doc_mem_usage(d: u64) -> usize {
    unsafe {
        if !word_is_node(d) {
            return 0;
        }
        let n = word_node(d);
        if node_is_spine(n) {
            ld64(n.add(SPINE_BYTES)) as usize
        } else {
            alloc::usable(n)
        }
    }
}

/// 1 for a non-spine root, else the node count.
pub fn doc_free_effort(d: u64) -> usize {
    unsafe {
        if word_is_node(d) && node_is_spine(word_node(d)) {
            ld64(word_node(d).add(SPINE_NODES)) as usize
        } else {
            1
        }
    }
}

pub fn doc_encoding(d: u64) -> &'static str {
    unsafe {
        if word_is_node(d) && matches!(node_kind(word_node(d)), NK_ARRAY | NK_OBJECT | NK_TARRAY) {
            "jtree"
        } else {
            "jpack"
        }
    }
}

/// Releases the key references held by the packed value at p.
pub unsafe fn packed_release_keys(p: *const u8, main: bool) {
    let t = *p;
    if !pk_is_nested(t) {
        return;
    }
    let (mut e, mut n) = (std::ptr::null(), 0);
    let mut q = pk_open(p, &mut e, &mut n);
    let obj = pk_is_object(t);
    while q != e {
        if obj {
            let mut id = 0;
            q = varint_get(q, &mut id);
            keys::decr(id, main);
        }
        if pk_is_nested(*q) {
            packed_release_keys(q, main);
        }
        q = pk_skip(q);
    }
}

/// Frees everything a word points at and releases its keys. `acct` selects
/// whether the allocation accumulator is updated (mutations on the main thread).
pub unsafe fn word_free(w: u64, main: bool, acct: bool) {
    if !word_is_node(w) {
        return;
    }
    let n = word_node(w);
    match node_kind(n) {
        NK_PACKED => packed_release_keys(n.add(PACKED_HDR), main),
        NK_ARRAY => {
            let len = node_len(n);
            for i in 0..len {
                word_free(*node_words(n).add(i as usize), main, acct);
            }
        }
        NK_OBJECT => {
            let len = node_len(n);
            for i in 0..len {
                let k = *node_words(n).add(i as usize * 2);
                if k != 0 {
                    keys::decr(word_key_id(k), main);
                    word_free(*node_words(n).add(i as usize * 2 + 1), main, acct);
                }
            }
        }
        _ => {}
    }
    if acct {
        alloc::node_free(n);
    } else {
        alloc::node_free_raw(n);
    }
}

/// Frees a whole document. May run on a lazy-free thread.
pub fn doc_free(d: u64) {
    unsafe { word_free(d, keys::on_main(), false) }
}
