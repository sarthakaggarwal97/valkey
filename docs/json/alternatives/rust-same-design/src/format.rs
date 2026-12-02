//! Byte formats of the storage engine (json_engine_format.h): the packed
//! format, spine words and heap nodes. Little-endian only; every multi-byte
//! field is read and written unaligned through the helpers here.
#![allow(dead_code)]

#[cfg(not(target_endian = "little"))]
compile_error!("the JSON engine needs a little-endian target");

#[inline(always)]
pub unsafe fn ld16(p: *const u8) -> u16 {
    (p as *const u16).read_unaligned()
}
#[inline(always)]
pub unsafe fn ld32(p: *const u8) -> u32 {
    (p as *const u32).read_unaligned()
}
#[inline(always)]
pub unsafe fn ld64(p: *const u8) -> u64 {
    (p as *const u64).read_unaligned()
}
#[inline(always)]
pub unsafe fn st16(p: *mut u8, v: u16) {
    (p as *mut u16).write_unaligned(v)
}
#[inline(always)]
pub unsafe fn st32(p: *mut u8, v: u32) {
    (p as *mut u32).write_unaligned(v)
}
#[inline(always)]
pub unsafe fn st64(p: *mut u8, v: u64) {
    (p as *mut u64).write_unaligned(v)
}

// ---- Packed tags ----
pub const PK_NULL: u8 = 0x00;
pub const PK_FALSE: u8 = 0x01;
pub const PK_TRUE: u8 = 0x02;
pub const PK_I8: u8 = 0x03;
pub const PK_I16: u8 = 0x04;
pub const PK_I32: u8 = 0x05;
pub const PK_I64: u8 = 0x06;
pub const PK_F64: u8 = 0x07;
pub const PK_STR16: u8 = 0x08;
pub const PK_STR16_NE: u8 = 0x09;
pub const PK_ARR8: u8 = 0x0A;
pub const PK_ARR16: u8 = 0x0B;
pub const PK_OBJ8: u8 = 0x0C;
pub const PK_OBJ16: u8 = 0x0D;
pub const PK_TARR: u8 = 0x0E;
pub const PK_TARR_END: u8 = 0x20;
pub const PK_INT0: u8 = 0x20;
pub const PK_SSTR: u8 = 0x40;
pub const PK_SSTR_NE: u8 = 0x80;
pub const PK_DEC: u8 = 0xC0;
pub const PK_RAW8: u8 = 0xFC;
pub const PK_RAW16: u8 = 0xFD;
pub const PK_DECX: u8 = 0xFE;

pub const PK_INT0_MAX: i64 = 31;
pub const PK_SSTR_MAX: u32 = 63;
pub const PK_SSTR_LEN_MASK: u8 = 0x3F;
pub const PK_LEN16_MAX: u32 = 65535;
pub const PK_RAW8_MAX: u32 = 255;
pub const PK_NARROW_MAX: u32 = 255;
pub const PK_HDR_NARROW: usize = 3;
pub const PK_HDR_WIDE: usize = 5;
pub const PK_DEC_SCALE_MAX: u32 = 15;
pub const PK_DECX_SIZE: usize = 10;

// ---- Typed array element kinds ----
pub const EK_NONE: u32 = 0;
pub const EK_I8: u32 = 1;
pub const EK_I16: u32 = 2;
pub const EK_I32: u32 = 3;
pub const EK_I64: u32 = 4;
pub const EK_F64: u32 = 5;
pub const EK_D8: u32 = 6;
pub const EK_D16: u32 = 7;
pub const EK_D32: u32 = 8;
pub const EK_D64: u32 = 9;
pub const EK_STR: u32 = 10; // heap TARRAY only
pub const EK_LIT: u32 = 11; // heap TARRAY only: null/false/true as packed tags
pub const EK_DEC_BASE: u32 = EK_D8 - EK_I8;
pub const EK_STR_SIZE: usize = 16;
pub const EK_STR_MAX: u32 = 15;
pub const EK_STR_NOESC: u8 = 0x80;
pub const EK_WIDTH: [usize; 12] = [0, 1, 2, 4, 8, 8, 1, 2, 4, 8, EK_STR_SIZE, 1];

#[inline(always)]
pub fn ek_is_int(k: u32) -> bool {
    (EK_I8..=EK_I64).contains(&k)
}
#[inline(always)]
pub fn ek_is_dec(k: u32) -> bool {
    (EK_D8..=EK_D64).contains(&k)
}
#[inline(always)]
pub fn ek_int_kind(k: u32) -> u32 {
    if k >= EK_D8 {
        k - EK_DEC_BASE
    } else {
        k
    }
}

#[inline(always)]
pub fn pk_is_string(t: u8) -> bool {
    (PK_SSTR..PK_DEC).contains(&t) || t == PK_STR16 || t == PK_STR16_NE
}
#[inline(always)]
pub fn pk_is_dec(t: u8) -> bool {
    (PK_DEC..PK_RAW8).contains(&t) || t == PK_DECX
}
#[inline(always)]
pub fn pk_is_array(t: u8) -> bool {
    t == PK_ARR8 || t == PK_ARR16
}
#[inline(always)]
pub fn pk_is_object(t: u8) -> bool {
    t == PK_OBJ8 || t == PK_OBJ16
}
#[inline(always)]
pub fn pk_is_typed(t: u8) -> bool {
    (PK_TARR..PK_TARR_END).contains(&t)
}
#[inline(always)]
pub fn pk_is_nested(t: u8) -> bool {
    (PK_ARR8..=PK_OBJ16).contains(&t)
}
#[inline(always)]
pub fn pk_is_int(t: u8) -> bool {
    (PK_INT0..PK_SSTR).contains(&t) || (PK_I8..=PK_I64).contains(&t)
}

// ---- key id varints ----
#[inline]
pub unsafe fn varint_put(mut p: *mut u8, mut v: u32) -> *mut u8 {
    while v >= 0x80 {
        *p = (v | 0x80) as u8;
        p = p.add(1);
        v >>= 7;
    }
    *p = v as u8;
    p.add(1)
}
#[inline(always)]
pub unsafe fn varint_get(mut p: *const u8, v: &mut u32) -> *const u8 {
    let mut b = *p as u32;
    p = p.add(1);
    if b < 0x80 {
        *v = b;
        return p;
    }
    let mut r = b & 0x7F;
    let mut shift = 7;
    loop {
        b = *p as u32;
        p = p.add(1);
        r |= (b & 0x7F) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            break;
        }
    }
    *v = r;
    p
}
#[inline]
pub fn varint_size(v: u32) -> u32 {
    if v < 0x80 {
        1
    } else if v < 0x4000 {
        2
    } else if v < 0x20_0000 {
        3
    } else if v < 0x1000_0000 {
        4
    } else {
        5
    }
}

// ---- reading packed values ----
/// A plain array or object at p: first child, end and count.
#[inline(always)]
pub unsafe fn pk_open(p: *const u8, end: &mut *const u8, count: &mut u32) -> *const u8 {
    let (first, size);
    if *p & 1 != 0 {
        size = ld16(p.add(1)) as usize;
        *count = ld16(p.add(3)) as u32;
        first = p.add(PK_HDR_WIDE);
    } else {
        size = *p.add(1) as usize;
        *count = *p.add(2) as u32;
        first = p.add(PK_HDR_NARROW);
    }
    *end = first.add(size);
    first
}

/// A typed array at p: first element, element kind, count and scale.
#[inline(always)]
pub unsafe fn pk_typed_open(p: *const u8, ekind: &mut u32, count: &mut u32, scale: &mut u8) -> *const u8 {
    let x = (*p - PK_TARR) as u32;
    *ekind = x / 2 + 1;
    let mut q;
    if x & 1 != 0 {
        *count = ld16(p.add(1)) as u32;
        q = p.add(3);
    } else {
        *count = *p.add(1) as u32;
        q = p.add(2);
    }
    if ek_is_dec(*ekind) {
        *scale = *q;
        q = q.add(1);
    } else {
        *scale = 0;
    }
    q
}

/// The byte after the packed value at p.
#[inline]
pub unsafe fn pk_skip(p: *const u8) -> *const u8 {
    let tag = *p;
    if tag >= PK_INT0 {
        if tag < PK_DEC {
            return p.add(1 + if tag >= PK_SSTR { (tag & PK_SSTR_LEN_MASK) as usize } else { 0 });
        }
        if tag < PK_RAW8 {
            return p.add(1 + (1usize << (tag & 3)));
        }
        if tag == PK_DECX {
            return p.add(PK_DECX_SIZE);
        }
        return if tag == PK_RAW8 { p.add(2 + *p.add(1) as usize) } else { p.add(3 + ld16(p.add(1)) as usize) };
    }
    match tag {
        PK_NULL | PK_FALSE | PK_TRUE => p.add(1),
        PK_I8 => p.add(2),
        PK_I16 => p.add(3),
        PK_I32 => p.add(5),
        PK_I64 | PK_F64 => p.add(9),
        PK_STR16 | PK_STR16_NE => p.add(3 + ld16(p.add(1)) as usize),
        PK_ARR8 | PK_OBJ8 => p.add(PK_HDR_NARROW + *p.add(1) as usize),
        PK_ARR16 | PK_OBJ16 => p.add(PK_HDR_WIDE + ld16(p.add(1)) as usize),
        _ => {
            let (mut ek, mut c, mut sc) = (0, 0, 0);
            let q = pk_typed_open(p, &mut ek, &mut c, &mut sc);
            q.add(c as usize * EK_WIDTH[ek as usize])
        }
    }
}

/// One integer element of a typed array, or the M of a decimal one.
#[inline(always)]
pub unsafe fn ek_int(p: *const u8, ekind: u32) -> i64 {
    match ek_int_kind(ekind) {
        EK_I8 => *p as i8 as i64,
        EK_I16 => ld16(p) as i16 as i64,
        EK_I32 => ld32(p) as i32 as i64,
        _ => ld64(p) as i64,
    }
}

#[inline(always)]
pub unsafe fn ek_store_int(p: *mut u8, ekind: u32, v: i64) {
    match ek_int_kind(ekind) {
        EK_I8 => *p = v as u8,
        EK_I16 => st16(p, v as u16),
        EK_I32 => st32(p, v as u32),
        _ => st64(p, v as u64),
    }
}

/// The integer held by an integer tag.
#[inline(always)]
pub unsafe fn pk_int(p: *const u8) -> i64 {
    match *p {
        PK_I8 => *p.add(1) as i8 as i64,
        PK_I16 => ld16(p.add(1)) as i16 as i64,
        PK_I32 => ld32(p.add(1)) as i32 as i64,
        PK_I64 => ld64(p.add(1)) as i64,
        t => (t - PK_INT0) as i64,
    }
}

/// The M of the packed decimal at p, and its scale.
#[inline(always)]
pub unsafe fn pk_decimal(p: *const u8, scale: &mut u32) -> i64 {
    if *p == PK_DECX {
        *scale = *p.add(1) as u32;
        return ld64(p.add(2)) as i64;
    }
    *scale = ((*p - PK_DEC) >> 2) as u32 + 1;
    ek_int(p.add(1), EK_I8 + (*p & 3) as u32)
}

/// The bytes of a string or raw number at p.
#[inline(always)]
pub unsafe fn pk_text<'a>(p: *const u8) -> &'a [u8] {
    let tag = *p;
    if (PK_SSTR..PK_DEC).contains(&tag) {
        return std::slice::from_raw_parts(p.add(1), (tag & PK_SSTR_LEN_MASK) as usize);
    }
    if tag == PK_RAW8 {
        return std::slice::from_raw_parts(p.add(2), *p.add(1) as usize);
    }
    let n = ld16(p.add(1)) as usize;
    std::slice::from_raw_parts(p.add(3), n)
}

// ---- Spine words ----
pub const W_TAG_MASK: u64 = 7;
pub const W_PTR: u64 = 0;
pub const W_INT: u64 = 3;
pub const W_STR: u64 = 4;
pub const W_SPECIAL: u64 = 7;
pub const W_NULL: u64 = W_SPECIAL;
pub const W_FALSE: u64 = W_SPECIAL | (1 << 3);
pub const W_TRUE: u64 = W_SPECIAL | (2 << 3);
pub const W_PZERO: u64 = W_SPECIAL | (3 << 3);
pub const W_NZERO: u64 = W_SPECIAL | (4 << 3);
pub const W_KEYID: u64 = W_SPECIAL | (5 << 3);
pub const W_SPECIAL_MASK: u64 = 0xFF;
pub const W_DEC_POS: u64 = 2;
pub const W_DEC_NEG: u64 = 6;
pub const W_DEC_SHIFT: u32 = 3;
pub const W_DEC_SCALES: u64 = 22;
pub const W_DEC_MAGNITUDE_MAX: u64 = ((1u64 << 61) - W_DEC_SCALES) / W_DEC_SCALES;
pub const W_STR_MAX: usize = 7;
pub const W_STR_LEN_SHIFT: u32 = 3;
pub const W_STR_NOESC: u64 = 0x40;
pub const W_STR_RAWNUM: u64 = 0x80;
pub const W_INT_SHIFT: u32 = 3;
pub const W_INT_MIN: i64 = -(1i64 << 60);
pub const W_INT_MAX: i64 = (1i64 << 60) - 1;

#[inline(always)]
pub fn word_tag(w: u64) -> u64 {
    w & W_TAG_MASK
}
#[inline(always)]
pub fn word_is_double(w: u64) -> bool {
    let t = word_tag(w);
    t == 1 || t == 5
}
#[inline(always)]
pub fn word_double(w: u64) -> u64 {
    // IEEE bits
    (w >> 3) | (w << 61)
}
#[inline(always)]
pub fn word_is_dec(w: u64) -> bool {
    let t = word_tag(w);
    t == W_DEC_POS || t == W_DEC_NEG
}
#[inline(always)]
pub fn dec_magnitude(m: i64) -> u64 {
    m.unsigned_abs()
}
#[inline(always)]
pub fn word_dec_fits(m: i64, scale: u32) -> bool {
    scale as u64 <= W_DEC_SCALES && dec_magnitude(m) <= W_DEC_MAGNITUDE_MAX
}
#[inline(always)]
pub fn word_dec(m: i64, scale: u32) -> u64 {
    ((dec_magnitude(m) * W_DEC_SCALES + (scale as u64 - 1)) << W_DEC_SHIFT) | if m < 0 { W_DEC_NEG } else { W_DEC_POS }
}
#[inline(always)]
pub fn word_decimal(w: u64, scale: &mut u32) -> i64 {
    let x = w >> W_DEC_SHIFT;
    let mag = x / W_DEC_SCALES;
    *scale = (x - mag * W_DEC_SCALES) as u32 + 1;
    if word_tag(w) == W_DEC_NEG {
        -(mag as i64)
    } else {
        mag as i64
    }
}
#[inline(always)]
pub fn word_key(id: u32) -> u64 {
    ((id as u64) << 32) | W_KEYID
}
#[inline(always)]
pub fn word_key_id(w: u64) -> u32 {
    (w >> 32) as u32
}
#[inline(always)]
pub fn double_fits_word(bits: u64) -> bool {
    let tag = bits >> 61;
    bits == 0 || bits == 1 << 63 || tag == 1 || tag == 5
}

/// Pointer of a heap-node word.
#[inline(always)]
pub fn word_node(w: u64) -> *mut u8 {
    w as usize as *mut u8
}
#[inline(always)]
pub fn node_word(n: *const u8) -> u64 {
    n as usize as u64
}
/// Bytes of an inline string word (valid while the word lives at `w`).
#[inline(always)]
pub fn word_str_len(w: u64) -> usize {
    ((w >> W_STR_LEN_SHIFT) & 7) as usize
}

// ---- Heap nodes ----
pub const NK_STR: u8 = 1;
pub const NK_BOXNUM: u8 = 2;
pub const NK_PACKED: u8 = 3;
pub const NK_ARRAY: u8 = 4;
pub const NK_TARRAY: u8 = 5;
pub const NK_OBJECT: u8 = 6;
pub const NK_MASK: u8 = 0x0F;
pub const STR_NOESC: u8 = 0x10;
pub const STR_RAWNUM: u8 = 0x20;
pub const STR_LONG: u8 = 0x40;
pub const STR_SHORT_MAX: u32 = 255;
pub const STR_SHORT_HDR: usize = 2;
pub const STR_LONG_HDR: usize = 5;
pub const PACKED_HDR: usize = 3;
pub const BOXNUM_SIZE: usize = 16;
pub const BOXNUM_VALUE: usize = 8;
pub const BOXNUM_SCALE: usize = 2;
pub const BOXNUM_INT: u8 = 0;
pub const BOXNUM_DOUBLE: u8 = 1;
pub const BOXNUM_DEC: u8 = 2;
pub const TARRAY_HDR: usize = 16;
pub const TARRAY_EKIND: usize = 1;
pub const TARRAY_SCALE: usize = 2;
pub const SPINE_HDR: usize = 32;
pub const SPINE_LEN: usize = 4;
pub const SPINE_CAP: usize = 8;
pub const SPINE_NODES: usize = 16;
pub const SPINE_BYTES: usize = 24;
pub const OBJECT_IDXW: usize = 1;
pub const OBJECT_LG: usize = 2;
pub const OBJECT_LIVE: usize = 12;
pub const OBJECT_ENTRY: usize = 16;
pub const OBJECT_MIN_LG: u32 = 2;
pub const OBJECT_HASH_MULT: u32 = 0x9E37_79B1;
pub const OBJECT_NO_ENTRY: u32 = 0xFFFF_FFFF;

#[inline(always)]
pub unsafe fn node_kind(n: *const u8) -> u8 {
    *n & NK_MASK
}
#[inline(always)]
pub unsafe fn node_len(n: *const u8) -> u32 {
    ld32(n.add(SPINE_LEN))
}
#[inline(always)]
pub unsafe fn node_is_spine(n: *const u8) -> bool {
    let k = node_kind(n);
    k == NK_ARRAY || k == NK_OBJECT
}
/// The words of an ARRAY, or the entries (key word, value word) of an OBJECT.
#[inline(always)]
pub unsafe fn node_words(n: *const u8) -> *mut u64 {
    n.add(SPINE_HDR) as *mut u64
}
#[inline(always)]
pub unsafe fn str_node_bytes<'a>(n: *const u8) -> &'a [u8] {
    if *n & STR_LONG != 0 {
        std::slice::from_raw_parts(n.add(STR_LONG_HDR), ld32(n.add(1)) as usize)
    } else {
        std::slice::from_raw_parts(n.add(STR_SHORT_HDR), *n.add(1) as usize)
    }
}
#[inline(always)]
pub unsafe fn object_index(n: *const u8) -> *mut u8 {
    n.add(SPINE_HDR + ld32(n.add(SPINE_CAP)) as usize * OBJECT_ENTRY) as *mut u8
}
#[inline(always)]
pub unsafe fn object_index_get(index: *const u8, width: u32, i: u32) -> u32 {
    match width {
        1 => {
            let v = *index.add(i as usize);
            if v == 0xFF {
                OBJECT_NO_ENTRY
            } else {
                v as u32
            }
        }
        2 => {
            let v = ld16(index.add(i as usize * 2));
            if v == 0xFFFF {
                OBJECT_NO_ENTRY
            } else {
                v as u32
            }
        }
        _ => ld32(index.add(i as usize * 4)),
    }
}
#[inline(always)]
pub unsafe fn object_index_set(index: *mut u8, width: u32, i: u32, v: u32) {
    match width {
        1 => *index.add(i as usize) = v as u8,
        2 => st16(index.add(i as usize * 2), v as u16),
        _ => st32(index.add(i as usize * 4), v),
    }
}
#[inline(always)]
pub fn object_home(keyid: u32, lg: u32) -> u32 {
    keyid.wrapping_mul(OBJECT_HASH_MULT) >> (32 - lg)
}
pub fn object_index_lg(count: u32) -> u32 {
    let mut lg = OBJECT_MIN_LG;
    while (1u64 << lg) * 3 < count as u64 * 4 {
        lg += 1;
    }
    lg
}
pub fn object_index_width(cap: u32) -> u32 {
    if cap < 0xFF {
        1
    } else if cap < 0xFFFF {
        2
    } else {
        4
    }
}
pub fn object_node_size(cap: u32) -> usize {
    SPINE_HDR + cap as usize * OBJECT_ENTRY + (1usize << object_index_lg(cap)) * object_index_width(cap) as usize
}
pub fn str_node_size(len: u32) -> usize {
    (if len <= STR_SHORT_MAX { STR_SHORT_HDR } else { STR_LONG_HDR }) + len as usize
}

/// Copies n bytes. Member names and most strings are short, and a call to
/// memcpy costs more than the copy: up to 32 bytes go as two fixed-size moves
/// that overlap in the middle.
#[inline(always)]
pub unsafe fn copy_short(s: *const u8, d: *mut u8, n: usize) {
    use std::ptr::copy_nonoverlapping as cp;
    if n >= 16 {
        if n <= 32 {
            cp(s, d, 16);
            cp(s.add(n - 16), d.add(n - 16), 16);
        } else {
            cp(s, d, n);
        }
    } else if n >= 8 {
        cp(s, d, 8);
        cp(s.add(n - 8), d.add(n - 8), 8);
    } else if n >= 4 {
        cp(s, d, 4);
        cp(s.add(n - 4), d.add(n - 4), 4);
    } else if n >= 2 {
        cp(s, d, 2);
        cp(s.add(n - 2), d.add(n - 2), 2);
    } else if n == 1 {
        *d = *s;
    }
}
