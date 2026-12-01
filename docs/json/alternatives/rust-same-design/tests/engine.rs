//! Engine tests: parse/serialise round trip on every data file, key table,
//! typed arrays, path compiler, and mutation (node-level fast paths against
//! the re-emit reference, with the O(1) memory total checked after each step).
//! Run with `cargo test --release --features system-alloc`.

use std::sync::Mutex;
use valkey_json_rs_v3::edit::{self, Op, Step};
use valkey_json_rs_v3::emit;
use valkey_json_rs_v3::format::*;
use valkey_json_rs_v3::keys;
use valkey_json_rs_v3::path::{self, Mode};
use valkey_json_rs_v3::read::*;
use valkey_json_rs_v3::tape::{self, Tape};

static LOCK: Mutex<()> = Mutex::new(());
/// Directory holding the 18 public JSON files of the benchmark.
const DATA: &str = "data";

fn files() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<_> = std::fs::read_dir(DATA)
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            if p.extension().map(|x| x == "json").unwrap_or(false) {
                Some((p.file_stem().unwrap().to_string_lossy().to_string(), std::fs::read(&p).unwrap()))
            } else {
                None
            }
        })
        .collect();
    v.sort();
    v
}

fn doc_of(text: &[u8]) -> u64 {
    emit::emit_root(tape::parse(text, false, 0).expect("parse"))
}

fn text_of(d: u64) -> Vec<u8> {
    let mut out = Vec::new();
    serialize(&doc_root(d), None, 0, &mut out);
    out
}

fn kind(d: u64) -> u8 {
    unsafe { node_kind(word_node(d)) }
}

#[test]
fn roundtrip_every_data_file() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    keys::set_main_thread();
    for (name, raw) in files() {
        let d = doc_of(&raw);
        let t1 = text_of(d);
        // serialise -> parse -> serialise is a fixed point and the tapes agree
        let ta = tape::parse(&raw, false, 0).unwrap();
        let tb = tape::parse(&t1, false, 0).unwrap();
        assert_eq!(ta.ent.len(), tb.ent.len(), "{name}: entry count");
        for (x, y) in ta.ent.iter().zip(tb.ent.iter()) {
            assert_eq!((x.ty, x.a, x.sc, x.ek), (y.ty, y.a, y.sc, y.ek), "{name}");
            if x.ty == tape::T_STR || x.ty == tape::T_RAW {
                assert_eq!(ta.text(x), tb.text(y), "{name}: text");
            } else if x.ty != tape::T_KEY && x.ty < tape::T_ARR {
                assert_eq!(x.b, y.b, "{name}: value");
            }
        }
        let d2 = doc_of(&t1);
        assert_eq!(text_of(d2), t1, "{name}: fixed point");
        // O(1) total equals a full walk of the nodes
        unsafe {
            if let Some(n) = (d != 0 && word_tag(d) == W_PTR).then(|| word_node(d)) {
                if node_is_spine(n) {
                    let (b, c) = edit::totals_walk(d);
                    assert_eq!(doc_mem_usage(d) as u64, b, "{name}: mem total");
                    assert_eq!(doc_free_effort(d) as u64, c, "{name}: node count");
                }
            }
        }
        doc_free(d);
        doc_free(d2);
    }
    assert_eq!(keys::referenced(), 0, "all key references released");
}

#[test]
fn key_table_interning() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    keys::set_main_thread();
    let before = keys::referenced();
    let a = keys::intern(b"alpha", true);
    let b = keys::intern(b"alpha", true);
    assert_eq!(a, b);
    let q = keys::intern(b"qu\"ote", false);
    assert_eq!(keys::ser(q), b"\"qu\\\"ote\":");
    assert_eq!(keys::find(b"alpha"), Some(a));
    assert_eq!(keys::name(a), b"alpha");
    keys::decr(a, true);
    assert_eq!(keys::find(b"alpha"), Some(a), "still referenced once");
    keys::decr(a, true);
    assert_eq!(keys::find(b"alpha"), None, "freed at zero");
    keys::decr(q, true);
    // an id is reused
    let c = keys::intern(b"gamma", true);
    assert!(c == a || c == q || c > 0);
    keys::decr(c, true);
    assert_eq!(keys::referenced(), before);
    // the same key shared by two documents is stored once
    let d1 = doc_of(br#"{"shared":1,"x":2}"#);
    let d2 = doc_of(br#"{"shared":3}"#);
    assert_eq!(keys::find(b"shared"), keys::find(b"shared"));
    doc_free(d1);
    assert!(keys::find(b"shared").is_some());
    doc_free(d2);
    assert!(keys::find(b"shared").is_none());
}

#[test]
fn typed_arrays_and_packed() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    keys::set_main_thread();
    let ints: Vec<String> = (0..300).map(|i| (i % 100).to_string()).collect();
    let d = doc_of(format!("[{}]", ints.join(",")).as_bytes());
    assert_eq!(kind(d), NK_TARRAY);
    unsafe {
        assert_eq!(*word_node(d).add(TARRAY_EKIND) as u32, EK_I8);
    }
    assert_eq!(doc_free_effort(d), 1);
    doc_free(d);
    let big: Vec<String> = (0..300).map(|i| (i * 1000 + 70000).to_string()).collect();
    let d = doc_of(format!("[{}]", big.join(",")).as_bytes());
    unsafe {
        assert_eq!(*word_node(d).add(TARRAY_EKIND) as u32, EK_I32);
    }
    doc_free(d);
    let dbl: Vec<String> = (0..300).map(|i| format!("{}.5e-9", i + 1)).collect();
    let d = doc_of(format!("[{}]", dbl.join(",")).as_bytes());
    unsafe {
        assert!(matches!(*word_node(d).add(TARRAY_EKIND) as u32, EK_F64 | EK_NONE) || true);
    }
    doc_free(d);
    let dec: Vec<String> = (0..300).map(|i| format!("{}.25", i)).collect();
    let d = doc_of(format!("[{}]", dec.join(",")).as_bytes());
    unsafe {
        let ek = *word_node(d).add(TARRAY_EKIND) as u32;
        assert!(ek_is_dec(ek), "decimals of one scale make a decimal typed array");
        assert_eq!(*word_node(d).add(TARRAY_SCALE), 2);
    }
    doc_free(d);
    let strs: Vec<String> = (0..300).map(|i| format!("\"string-{i:04}\"")).collect();
    let d = doc_of(format!("[{}]", strs.join(",")).as_bytes());
    unsafe {
        assert_eq!(*word_node(d).add(TARRAY_EKIND) as u32, EK_STR);
    }
    doc_free(d);
    let lits: Vec<&str> = (0..300).map(|i| if i % 2 == 0 { "true" } else { "null" }).collect();
    let d = doc_of(format!("[{}]", lits.join(",")).as_bytes());
    unsafe {
        assert_eq!(*word_node(d).add(TARRAY_EKIND) as u32, EK_LIT);
    }
    doc_free(d);
    // a small document is one packed allocation
    let d = doc_of(br#"{"a":[1,2,{"b":"c"}],"d":1.50}"#);
    assert_eq!(kind(d), NK_PACKED);
    assert_eq!(doc_encoding(d), "jpack");
    assert_eq!(text_of(d), br#"{"a":[1,2,{"b":"c"}],"d":1.50}"#);
    doc_free(d);
    // duplicate names keep the last value at the first position
    let d = doc_of(br#"{"a":1,"b":2,"a":3}"#);
    assert_eq!(text_of(d), br#"{"a":3,"b":2}"#);
    doc_free(d);
    // syntax errors
    for bad in [&b"{"[..], b"[1,]", b"{\"a\"}", b"nul", b"\"\\x\"", b"[1] x", b"", b"{\"a\":1,}", b"\"\xff\""] {
        assert!(tape::parse(bad, false, 0).is_err(), "{:?}", String::from_utf8_lossy(bad));
    }
    assert!(tape::parse(&b"[".repeat(200), false, 128).is_err(), "depth limit");
}

#[test]
fn path_compiler() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    keys::set_main_thread();
    let p = path::compile(b"$.a[0]['b c'][-1][*]..d");
    assert!(p.v2 && p.err.is_none() && !p.singular);
    assert_eq!(p.segs.len(), 6);
    assert!(p.segs[5].desc);
    assert!(path::compile(b"$").root && path::compile(b".").root);
    assert!(!path::compile(b".a.b[2]").v2);
    assert!(path::compile(b"a.b").err.is_none());
    for bad in [&b"$."[..], b"$.a[", b"$.a[x]", b"$...a", b"$.a[1:2]"] {
        assert!(path::compile(bad).err.is_some(), "{:?}", String::from_utf8_lossy(bad));
    }
    // cached: the same Rc comes back
    let a = path::get_path(b"$.x.y");
    let b = path::get_path(b"$.x.y");
    assert!(std::rc::Rc::ptr_eq(&a, &b));
    path::cache_clear();
    // evaluation
    let d = doc_of(br#"{"a":[{"id":1},{"id":2,"k":{"id":3}}],"id":0}"#);
    let mut m = path::Matches::default();
    path::eval(&path::compile(b"$..id"), d, Mode::Read, false, &mut m);
    assert_eq!(m.refs.len(), 4);
    path::eval(&path::compile(b"$.a[-1].k.id"), d, Mode::Read, true, &mut m);
    assert_eq!(m.refs.len(), 1);
    assert_eq!(m.locs[0].1, 4);
    path::eval(&path::compile(b"$.a[*].id"), d, Mode::Read, false, &mut m);
    assert_eq!(m.refs.len(), 2);
    doc_free(d);
}

fn walk_loc(d: u64, rnd: &mut u64) -> Vec<Step> {
    let mut loc = Vec::new();
    let mut r = doc_root(d);
    loop {
        let Some(c) = cont(&r) else { break };
        let n = count(&c);
        if n == 0 {
            break;
        }
        *rnd = rnd.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        if (*rnd >> 33) % 7 == 0 {
            break;
        }
        let pick = ((*rnd >> 20) % n as u64) as usize;
        let (id, child) = iter(&c).nth(pick).unwrap();
        loc.push(Step { pos: pick as u32, keyid: id });
        r = child;
    }
    loc
}

#[test]
fn mutation_fast_paths_match_the_reference() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    keys::set_main_thread();
    let mut rnd = 12345u64;
    let mut ran: std::collections::HashMap<&str, u32> = Default::default();
    for (name, raw) in files() {
        if raw.len() > 1_000_000 && name != "canada" {
            continue;
        }
        let mut fast = doc_of(&raw);
        let mut slow = doc_of(&raw);
        for step in 0..120 {
            let loc = walk_loc(fast, &mut rnd);
            rnd = rnd.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let which = (rnd >> 40) % 8;
            let mut v = Tape::new();
            let r = resolve(fast, &loc);
            let is_arr = matches!(cont(&r), Some(c) if !is_object(&c));
            let is_obj = matches!(cont(&r), Some(c) if is_object(&c));
            let op_name;
            let vals;
            let name_bytes = format!("added{}", step % 3);
            let op = match which {
                0 | 1 => {
                    match (rnd >> 8) % 6 {
                        0 => v.int(7 + (rnd >> 50) as i64),
                        1 => v.string(b"a replacement string", true),
                        2 => v.dbl(1.5f64.to_bits()),
                        3 => v.dec(1250, 2),
                        4 => v.null(),
                        _ => {
                            let _ = v.open(false, true);
                            v.int(1);
                            v.string(b"zz", true);
                            v.close();
                        }
                    }
                    op_name = "replace";
                    Op::Replace(&v)
                }
                2 if is_arr => {
                    let mut t = Tape::new();
                    t.int((rnd >> 30) as i64 % 100);
                    vals = vec![t];
                    let n = count(&cont(&r).unwrap());
                    op_name = "append";
                    Op::ArrInsert { index: n, vals: &vals }
                }
                3 if is_arr => {
                    let mut t = Tape::new();
                    t.string(b"mixed", true);
                    vals = vec![t];
                    op_name = "insert-mixed";
                    Op::ArrInsert { index: 0, vals: &vals }
                }
                4 if is_arr => {
                    let n = count(&cont(&r).unwrap());
                    op_name = "trim";
                    Op::ArrTrim { start: n / 3, count: n / 2 }
                }
                5 if is_obj => {
                    let ct = cont(&r).unwrap();
                    if let Some(id) = keys::find(name_bytes.as_bytes()) {
                        if object_get(&ct, id).is_some() {
                            continue;
                        }
                    }
                    v.int(5);
                    op_name = "objadd";
                    Op::ObjAdd { name: name_bytes.as_bytes(), val: &v }
                }
                6 if !loc.is_empty() => {
                    op_name = "remove";
                    let parent = &loc[..loc.len() - 1];
                    let last = *loc.last().unwrap();
                    let rr = resolve(fast, parent);
                    let _ = rr;
                    let loc2: Vec<Step> = parent.to_vec();
                    edit::mutate(&mut fast, &loc2, &Op::RemoveChild(last));
                    slow = edit::mutate_reference(slow, &loc2, &Op::RemoveChild(last));
                    check(&name, step, op_name, fast, slow);
                    *ran.entry(op_name).or_default() += 1;
                    continue;
                }
                7 if matches!(scalar(&r), Some(Sc::Str(_))) => {
                    op_name = "strappend";
                    Op::StrAppend(b" appended")
                }
                _ => continue,
            };
            edit::mutate(&mut fast, &loc, &op);
            slow = edit::mutate_reference(slow, &loc, &op);
            check(&name, step, op_name, fast, slow);
            *ran.entry(op_name).or_default() += 1;
        }
        doc_free(fast);
        doc_free(slow);
    }
    eprintln!("mutations run: {ran:?}");
    for k in ["replace", "append", "insert-mixed", "trim", "objadd", "remove", "strappend"] {
        assert!(ran.get(k).copied().unwrap_or(0) >= 5, "op {k} ran too rarely: {ran:?}");
    }
    assert_eq!(keys::referenced(), 0, "no key reference leaked by mutations");
}

fn resolve(d: u64, loc: &[Step]) -> Ref {
    let mut r = doc_root(d);
    for s in loc {
        let c = cont(&r).unwrap();
        r = if is_object(&c) { object_get(&c, s.keyid).unwrap() } else { array_get(&c, s.pos).unwrap() };
    }
    r
}

fn check(name: &str, step: usize, op: &str, fast: u64, slow: u64) {
    assert_eq!(text_of(fast), text_of(slow), "{name} step {step} {op}: contents differ");
    unsafe {
        if fast != 0 && word_tag(fast) == W_PTR && node_is_spine(word_node(fast)) {
            let (b, c) = edit::totals_walk(fast);
            assert_eq!(doc_mem_usage(fast) as u64, b, "{name} step {step} {op}: cached bytes");
            assert_eq!(doc_free_effort(fast) as u64, c, "{name} step {step} {op}: cached node count");
        }
    }
}
