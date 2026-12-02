//! The command set (json_cmd.c). Commands read their arguments and write
//! their replies straight through the module API: no argument vector, no
//! intermediate reply tree. A read walks the document in place and appends
//! each match to one reply buffer.

use crate::edit::{self, Op, Step};
use crate::emit;
use crate::keys;
use crate::num;
use crate::path::{self, Matches, Mode, PErr, Path};
use crate::read::*;
use crate::small::Small;
use crate::tape::{self, JErr, Tape};
use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::rc::Rc;
use std::sync::atomic::{AtomicPtr, Ordering};
use valkey_module::raw::{self, RedisModuleCtx, RedisModuleKey, RedisModuleString, Status};

const MSG_PARSE: &str = "SYNTAXERR Failed to parse JSON string due to syntax error";
const MSG_INVALID_PATH: &str = "SYNTAXERR Invalid JSON path";
const MSG_PATH_NOT_EXIST: &str = "NONEXISTENT JSON path does not exist";
const MSG_KEY_NOT_FOUND: &str = "NONEXISTENT Document key does not exist";
const MSG_NOT_DOC_KEY: &str = "WRONGTYPE Not a JSON document key";
const MSG_NOT_NUMBER: &str = "WRONGTYPE JSON element is not a number";
const MSG_NOT_BOOL: &str = "WRONGTYPE JSON element is not a bool";
const MSG_NOT_STRING: &str = "WRONGTYPE JSON element is not a string";
const MSG_NOT_OBJECT: &str = "WRONGTYPE JSON element is not an object";
const MSG_NOT_ARRAY: &str = "WRONGTYPE JSON element is not an array";
const MSG_VALUE_NOT_NUMBER: &str = "WRONGTYPE Value is not a number";
const MSG_VALUE_NOT_STRING: &str = "WRONGTYPE Value is not a string";
const MSG_VALUE_NOT_INTEGER: &str = "WRONGTYPE Value is not an integer";
const MSG_COMMAND_SYNTAX: &str = "SYNTAXERR Command syntax error";
const MSG_MULT_OVERFLOW: &str = "OVERFLOW Multiplication would overflow";
const MSG_ADD_OVERFLOW: &str = "OVERFLOW Addition would overflow";
const MSG_UNKNOWN_SUBCOMMAND: &str = "SYNTAXERR Unknown subcommand";
const MSG_DEPTH_LIMIT: &str = "LIMIT Document path nesting limit is exceeded";
const MSG_SIZE_LIMIT: &str = "LIMIT Document size limit is exceeded";
const MSG_NEW_KEY_NOT_ROOT: &str = "SYNTAXERR A new Valkey key's path must be root";
const MSG_KEY_OPEN: &str = "ERROR Unable to open valkeymodule key";

const MAX_PATH_LIMIT: u32 = 128;

static TYPE_PTR: AtomicPtr<raw::RedisModuleType> = AtomicPtr::new(std::ptr::null_mut());

// ---------------------------------------------------------------------------
// Command context
// ---------------------------------------------------------------------------

struct C {
    ctx: *mut RedisModuleCtx,
    argv: *mut *mut RedisModuleString,
    argc: usize,
}

impl C {
    #[inline]
    fn a(&self, i: usize) -> &'static [u8] {
        unsafe {
            let mut l = 0usize;
            let p = raw::RedisModule_StringPtrLen.unwrap()(*self.argv.add(i), &mut l);
            std::slice::from_raw_parts(p as *const u8, l)
        }
    }
    #[inline]
    fn s(&self, i: usize) -> *mut RedisModuleString {
        unsafe { *self.argv.add(i) }
    }
    fn err(&self, m: &str) {
        let c = CString::new(m).unwrap_or_else(|_| CString::new("ERR").unwrap());
        unsafe { raw::RedisModule_ReplyWithError.unwrap()(self.ctx, c.as_ptr()) };
    }
    #[inline]
    fn int(&self, v: i64) {
        unsafe { raw::RedisModule_ReplyWithLongLong.unwrap()(self.ctx, v) };
    }
    #[inline]
    fn null(&self) {
        unsafe { raw::RedisModule_ReplyWithNull.unwrap()(self.ctx) };
    }
    #[inline]
    fn buf(&self, b: &[u8]) {
        unsafe { raw::RedisModule_ReplyWithStringBuffer.unwrap()(self.ctx, b.as_ptr() as *const c_char, b.len()) };
    }
    #[inline]
    fn simple(&self, s: &CStr) {
        unsafe { raw::RedisModule_ReplyWithSimpleString.unwrap()(self.ctx, s.as_ptr()) };
    }
    #[inline]
    fn array(&self, n: usize) {
        unsafe { raw::RedisModule_ReplyWithArray.unwrap()(self.ctx, n as i64) };
    }
    fn wrong_arity(&self) {
        unsafe { raw::RedisModule_WrongArity.unwrap()(self.ctx) };
    }
    fn trusted(&self) -> bool {
        let f = unsafe { raw::RedisModule_GetContextFlags.unwrap()(self.ctx) } as u32;
        f & (raw::REDISMODULE_CTX_FLAGS_REPLICATED | raw::REDISMODULE_CTX_FLAGS_LOADING) != 0
    }
    /// Replicates the command and publishes the keyspace event of a write.
    fn publish(&self, event: &CStr, key: usize) {
        unsafe {
            raw::RedisModule_ReplicateVerbatim.unwrap()(self.ctx);
            raw::RedisModule_NotifyKeyspaceEvent.unwrap()(self.ctx, raw::REDISMODULE_NOTIFY_GENERIC, event.as_ptr(), self.s(key));
        }
    }
}

#[derive(PartialEq, Eq)]
enum KS {
    Doc,
    Missing,
    Wrong,
}

struct Key {
    k: *mut RedisModuleKey,
}
impl Drop for Key {
    fn drop(&mut self) {
        if !self.k.is_null() {
            unsafe { raw::RedisModule_CloseKey.unwrap()(self.k) };
        }
    }
}

impl Key {
    fn open(c: &C, i: usize, write: bool) -> Option<Key> {
        let mode = if write { raw::REDISMODULE_READ | raw::REDISMODULE_WRITE } else { raw::REDISMODULE_READ };
        let k = unsafe { raw::RedisModule_OpenKey.unwrap()(c.ctx, c.s(i), mode as c_int) };
        // Opening a missing key for reading gives NULL: that is "missing".
        if k.is_null() && write {
            None
        } else {
            Some(Key { k })
        }
    }
    fn state(&self) -> KS {
        if self.k.is_null() {
            return KS::Missing;
        }
        unsafe {
            if raw::RedisModule_ModuleTypeGetType.unwrap()(self.k) == TYPE_PTR.load(Ordering::Relaxed) {
                KS::Doc
            } else if raw::RedisModule_KeyType.unwrap()(self.k) == raw::REDISMODULE_KEYTYPE_EMPTY as c_int {
                KS::Missing
            } else {
                KS::Wrong
            }
        }
    }
    #[inline]
    fn doc(&self) -> u64 {
        unsafe { raw::RedisModule_ModuleTypeGetValue.unwrap()(self.k) as usize as u64 }
    }
    /// Makes a key that holds a document hold `d` instead. The document it
    /// held was already released by the engine.
    fn store(&self, d: u64) {
        unsafe {
            let mut old: *mut c_void = std::ptr::null_mut();
            raw::RedisModule_ModuleTypeReplaceValue.unwrap()(
                self.k,
                TYPE_PTR.load(Ordering::Relaxed),
                d as usize as *mut c_void,
                &mut old,
            );
        }
    }
    fn set_new(&self, d: u64) {
        unsafe {
            raw::RedisModule_ModuleTypeSetValue.unwrap()(self.k, TYPE_PTR.load(Ordering::Relaxed), d as usize as *mut c_void);
        }
    }
    fn delete(&self) {
        unsafe { raw::RedisModule_DeleteKey.unwrap()(self.k) };
    }
}

/// Replies for a key that is not a document. Returns true if it replied.
fn reply_key_state(c: &C, ks: KS, missing: Option<&str>) -> bool {
    match ks {
        KS::Doc => false,
        KS::Wrong => {
            c.err(MSG_NOT_DOC_KEY);
            true
        }
        KS::Missing => {
            match missing {
                Some(m) => c.err(m),
                None => c.null(),
            }
            true
        }
    }
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

struct Query {
    path: Rc<Path>,
    m: Matches,
    err: Option<PErr>,
    v2: bool,
}

thread_local! {
    static POOL: RefCell<Vec<Matches>> = const { RefCell::new(Vec::new()) };
}

impl Drop for Query {
    fn drop(&mut self) {
        // keep the buffers for the next command: no allocation per query
        let mut m = std::mem::take(&mut self.m);
        if m.refs.capacity() <= 4096 && m.steps.capacity() <= 4096 {
            m.refs.clear();
            m.locs.clear();
            m.steps.clear();
            m.inserts.clear();
            POOL.with(|p| {
                let mut p = p.borrow_mut();
                if p.len() < 4 {
                    p.push(m);
                }
            });
        }
    }
}

fn run(p: &[u8], d: u64, mode: Mode, track: bool) -> Query {
    let path = path::get_path(p);
    let mut m = POOL.with(|p| p.borrow_mut().pop()).unwrap_or_default();
    let err = path::eval(&path, d, mode, track, &mut m);
    let v2 = path.v2;
    Query { path, m, err, v2 }
}

fn qerr(q: &Query, lenient: bool) -> Option<&'static str> {
    let mut e = q.err;
    if e.is_none() && !lenient && q.path.err.is_none() {
        e = q.m.raw_err;
        if e == Some(PErr::NotExist) {
            e = None;
        }
    }
    e.map(|e| e.msg())
}

#[inline]
fn bit(t: JT) -> u32 {
    1 << (t as u32)
}
const MASK_NUMBER: u32 = (1 << JT::Int as u32) | (1 << JT::Num as u32);
const MASK_BOOL: u32 = (1 << JT::True as u32) | (1 << JT::False as u32);
const MASK_STRING: u32 = 1 << JT::Str as u32;
const MASK_OBJECT: u32 = 1 << JT::Obj as u32;
const MASK_ARRAY: u32 = 1 << JT::Arr as u32;

fn legacy_check(q: &Query, mask: u32, wrong: &'static str) -> Option<&'static str> {
    if q.v2 {
        return None;
    }
    if q.m.refs.is_empty() {
        return Some(MSG_PATH_NOT_EXIST);
    }
    if !q.m.refs.iter().any(|r| bit(jtype(r)) & mask != 0) {
        return Some(wrong);
    }
    None
}

fn reply_ops(c: &C, ops: &[Option<i64>], v2: bool, pick_last: bool) {
    if v2 {
        c.array(ops.len());
        for o in ops {
            match o {
                Some(v) => c.int(*v),
                None => c.null(),
            }
        }
        return;
    }
    let it: Box<dyn Iterator<Item = &Option<i64>>> = if pick_last { Box::new(ops.iter().rev()) } else { Box::new(ops.iter()) };
    for o in it {
        if let Some(v) = o {
            return c.int(*v);
        }
    }
    c.null();
}

/// Order to apply changes in: deeper before shallower, higher indexes first.
fn apply_order(m: &Matches) -> Small<usize, 8> {
    let mut o: Small<usize, 8> = Small::new();
    for i in 0..m.refs.len() {
        o.push(i);
    }
    if o.len() > 1 {
        o.sort_by(|&a, &b| lex(m.loc(b), m.loc(a)));
    }
    o
}

fn lex(a: &[Step], b: &[Step]) -> std::cmp::Ordering {
    for (x, y) in a.iter().zip(b.iter()) {
        if x.pos != y.pos || x.keyid != y.keyid {
            return x.pos.cmp(&y.pos).then(x.keyid.cmp(&y.keyid));
        }
    }
    a.len().cmp(&b.len())
}

fn max_depth(m: &Matches) -> u32 {
    let mut d = (0..m.locs.len()).map(|i| m.locs[i].1).max().unwrap_or(0);
    for (_, l, _) in &m.inserts {
        d = d.max(l + 1);
    }
    d
}

fn depth_exceeded(c: &C, path_depth: u32, value_depth: u32) -> bool {
    let depth = path_depth + value_depth;
    if c.trusted() {
        depth > crate::LOAD_DEPTH_LIMIT
    } else {
        depth > MAX_PATH_LIMIT
    }
}

fn parse_value(c: &C, s: &[u8]) -> Result<Tape, &'static str> {
    match tape::parse(s, false, MAX_PATH_LIMIT) {
        Ok(t) => Ok(t),
        Err((e, _)) => {
            if c.trusted() {
                let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
                if let Ok(t) = tape::parse(&s[..end], true, crate::LOAD_DEPTH_LIMIT) {
                    return Ok(t);
                }
            }
            Err(match e {
                JErr::Depth => MSG_DEPTH_LIMIT,
                JErr::TooBig => MSG_SIZE_LIMIT,
                _ => MSG_PARSE,
            })
        }
    }
}

fn resolve(d: u64, loc: &[Step]) -> Option<Ref> {
    let mut r = doc_root(d);
    for s in loc {
        let c = cont(&r)?;
        r = if is_object(&c) { object_get(&c, s.keyid)? } else { array_get(&c, s.pos)? };
    }
    Some(r)
}

thread_local! {
    static SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn with_scratch<R>(f: impl FnOnce(&mut Vec<u8>) -> R) -> R {
    let mut v = SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
    v.clear();
    let r = f(&mut v);
    if v.capacity() <= (1 << 20) {
        SCRATCH.with(|s| *s.borrow_mut() = v);
    }
    r
}

// ---------------------------------------------------------------------------
// JSON.GET / JSON.MGET
// ---------------------------------------------------------------------------

fn get_option_args(tok: &[u8]) -> usize {
    if tok.is_empty() {
        return 0;
    }
    let c0 = tok[0] | 0x20;
    if c0 != b'n' && c0 != b's' && c0 != b'i' {
        return 0;
    }
    if tok.eq_ignore_ascii_case(b"NEWLINE") || tok.eq_ignore_ascii_case(b"SPACE") || tok.eq_ignore_ascii_case(b"INDENT") {
        return 2;
    }
    if tok.eq_ignore_ascii_case(b"NOESCAPE") {
        return 1;
    }
    0
}

fn append_match_array(out: &mut Vec<u8>, m: &Matches, fmt: Option<&Fmt>, level: u32) {
    out.push(b'[');
    if let Some(f) = fmt {
        out.extend_from_slice(&f.newline);
    }
    let n = m.refs.len();
    for (i, r) in m.refs.iter().enumerate() {
        if let Some(f) = fmt {
            for _ in 0..level {
                out.extend_from_slice(&f.indent);
            }
        }
        serialize(r, fmt, level, out);
        if i + 1 < n {
            out.push(b',');
        }
        if let Some(f) = fmt {
            out.extend_from_slice(&f.newline);
        }
    }
    if let Some(f) = fmt {
        for _ in 0..level.saturating_sub(1) {
            out.extend_from_slice(&f.indent);
        }
    }
    out.push(b']');
}

/// What JSON.GET with one path replies for an evaluated query.
fn append_get(out: &mut Vec<u8>, q: &Query, fmt: Option<&Fmt>) -> Option<&'static str> {
    if let Some(e) = qerr(q, true) {
        return Some(e);
    }
    if !q.v2 && q.m.refs.is_empty() {
        return Some(MSG_PATH_NOT_EXIST);
    }
    if !q.v2 {
        out.reserve(serialize_size_hint(&q.m.refs[0]));
        serialize(&q.m.refs[0], fmt, 0, out);
    } else if q.m.refs.is_empty() {
        out.extend_from_slice(b"[]");
    } else {
        if q.m.refs.len() == 1 {
            out.reserve(serialize_size_hint(&q.m.refs[0]) + 2);
        }
        append_match_array(out, &q.m, fmt, 1);
    }
    None
}

fn cmd_get(c: &C) {
    if c.argc < 2 {
        return c.wrong_arity();
    }
    let mut fmt = Fmt::default();
    let (mut has_fmt, mut num_paths) = (false, 0usize);
    let mut first_path: &[u8] = b".";
    let mut i = 2;
    while i < c.argc {
        let tok = c.a(i);
        let skip = get_option_args(tok);
        if skip == 2 {
            if i == c.argc - 1 {
                return c.err(MSG_COMMAND_SYNTAX);
            }
            let arg = c.a(i + 1).to_vec();
            has_fmt = true;
            if tok.eq_ignore_ascii_case(b"NEWLINE") {
                fmt.newline = arg;
            } else if tok.eq_ignore_ascii_case(b"SPACE") {
                fmt.space = arg;
            } else {
                fmt.indent = arg;
            }
        } else if skip == 0 {
            if num_paths == 0 {
                first_path = tok;
            }
            num_paths += 1;
        }
        i += if skip != 0 { skip } else { 1 };
    }
    let fmt_ref = if has_fmt { Some(&fmt) } else { None };
    let Some(key) = Key::open(c, 1, false) else { return c.err(MSG_KEY_OPEN) };
    if reply_key_state(c, key.state(), None) {
        return;
    }
    let d = key.doc();
    with_scratch(|out| {
        let err = if num_paths <= 1 {
            let q = run(first_path, d, Mode::Read, false);
            append_get(out, &q, fmt_ref)
        } else {
            append_get_multi(out, c, d, num_paths, fmt_ref)
        };
        match err {
            Some(e) => c.err(e),
            None => c.buf(out),
        }
    });
}

fn append_get_multi(out: &mut Vec<u8>, c: &C, d: u64, num_paths: usize, fmt: Option<&Fmt>) -> Option<&'static str> {
    let mut any_v2 = false;
    let mut i = 2;
    while i < c.argc {
        let tok = c.a(i);
        let skip = get_option_args(tok);
        if skip == 0 && tok.first() == Some(&b'$') {
            any_v2 = true;
        }
        i += if skip != 0 { skip } else { 1 };
    }
    out.push(b'{');
    if let Some(f) = fmt {
        out.extend_from_slice(&f.newline);
    }
    let mut seen = 0;
    let mut i = 2;
    while i < c.argc {
        let p = c.a(i);
        let skip = get_option_args(p);
        if skip != 0 {
            i += skip;
            continue;
        }
        i += 1;
        seen += 1;
        let path = path::get_path(p);
        let mut m = Matches::default();
        let e = path::eval(&path, d, Mode::Read, false, &mut m);
        let v2 = path.v2 || any_v2;
        if let Some(e) = e {
            return Some(e.msg());
        }
        if !v2 && m.refs.is_empty() {
            return Some(MSG_PATH_NOT_EXIST);
        }
        if let Some(f) = fmt {
            out.extend_from_slice(&f.indent);
        }
        write_quoted(p, false, out);
        out.push(b':');
        if let Some(f) = fmt {
            out.extend_from_slice(&f.space);
        }
        if v2 {
            append_match_array(out, &m, fmt, 2);
        } else {
            serialize(&m.refs[0], fmt, 1, out);
        }
        if seen < num_paths {
            out.push(b',');
        }
        if let Some(f) = fmt {
            out.extend_from_slice(&f.newline);
        }
    }
    out.push(b'}');
    None
}

fn cmd_mget(c: &C) {
    if c.argc < 3 {
        return c.wrong_arity();
    }
    let nkeys = c.argc - 2;
    let p = c.a(c.argc - 1);
    let mut replies: Vec<Option<Vec<u8>>> = Vec::with_capacity(nkeys);
    let mut err: Option<&'static str> = None;
    for i in 0..nkeys {
        let Some(key) = Key::open(c, i + 1, false) else {
            replies.push(None);
            continue;
        };
        match key.state() {
            KS::Wrong => {
                err = Some(MSG_NOT_DOC_KEY);
                break;
            }
            KS::Missing => replies.push(None),
            KS::Doc => {
                let q = run(p, key.doc(), Mode::Read, false);
                let mut out = Vec::new();
                match append_get(&mut out, &q, None) {
                    None => replies.push(Some(out)),
                    Some(e) if e == MSG_INVALID_PATH || e == MSG_PATH_NOT_EXIST => replies.push(None),
                    Some(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
        }
    }
    if let Some(e) = err {
        return c.err(e);
    }
    c.array(nkeys);
    for r in &replies {
        match r {
            Some(b) => c.buf(b),
            None => c.null(),
        }
    }
}

// ---------------------------------------------------------------------------
// Read commands that reply one value per match
// ---------------------------------------------------------------------------

fn optional_path<'a>(c: &'a C) -> &'static [u8] {
    if c.argc == 3 {
        c.a(2)
    } else {
        b"."
    }
}

fn read_query(c: &C, p: &[u8], missing: Option<&str>) -> Option<(Key, Query)> {
    let Some(key) = Key::open(c, 1, false) else {
        c.err(MSG_KEY_OPEN);
        return None;
    };
    if reply_key_state(c, key.state(), missing) {
        return None;
    }
    let q = run(p, key.doc(), Mode::Read, false);
    if let Some(e) = qerr(&q, true) {
        c.err(e);
        return None;
    }
    Some((key, q))
}

fn cmd_length(c: &C, mask: u32, wrong: &'static str) {
    if c.argc != 2 && c.argc != 3 {
        return c.wrong_arity();
    }
    let Some((_key, q)) = read_query(c, optional_path(c), None) else { return };
    if let Some(e) = legacy_check(&q, mask, wrong) {
        return c.err(e);
    }
    let ops: Vec<Option<i64>> = q
        .m
        .refs
        .iter()
        .map(|r| {
            if bit(jtype(r)) & mask == 0 {
                None
            } else if mask == MASK_STRING {
                match scalar(r) {
                    Some(Sc::Str(t)) => Some(t.bytes().len() as i64),
                    _ => None,
                }
            } else {
                cont(r).map(|c| count(&c) as i64)
            }
        })
        .collect();
    reply_ops(c, &ops, q.v2, false);
}

fn reply_object_keys(c: &C, r: &Ref) {
    match cont(r) {
        Some(ct) if is_object(&ct) && count(&ct) > 0 => {
            c.array(count(&ct) as usize);
            for (id, _) in iter(&ct) {
                c.buf(keys::name(id));
            }
        }
        _ => c.array(0),
    }
}

fn cmd_objkeys(c: &C) {
    if c.argc != 2 && c.argc != 3 {
        return c.wrong_arity();
    }
    let p = optional_path(c);
    let Some(key) = Key::open(c, 1, false) else { return c.err(MSG_KEY_OPEN) };
    if reply_key_state(c, key.state(), None) {
        return;
    }
    let q = run(p, key.doc(), Mode::Read, false);
    let mut err = qerr(&q, true);
    if err.is_none() {
        err = legacy_check(&q, MASK_OBJECT, MSG_NOT_OBJECT);
    }
    if let Some(e) = err {
        if e == MSG_INVALID_PATH || e == MSG_PATH_NOT_EXIST {
            c.null();
        } else {
            c.err(e);
        }
    } else if q.v2 {
        c.array(q.m.refs.len());
        for r in &q.m.refs {
            reply_object_keys(c, r);
        }
    } else {
        match q.m.refs.iter().find(|r| matches!(cont(r), Some(ct) if is_object(&ct) && count(&ct) > 0)) {
            Some(r) => reply_object_keys(c, r),
            None => c.array(0),
        }
    }
}

fn type_name(r: &Ref) -> &'static CStr {
    match jtype(r) {
        JT::Null => c"null",
        JT::False | JT::True => c"boolean",
        JT::Int => c"integer",
        JT::Num => c"number",
        JT::Str => c"string",
        JT::Arr => c"array",
        JT::Obj => c"object",
    }
}

fn cmd_type(c: &C) {
    if c.argc != 2 && c.argc != 3 {
        return c.wrong_arity();
    }
    let p = optional_path(c);
    let Some(key) = Key::open(c, 1, false) else { return c.err(MSG_KEY_OPEN) };
    if reply_key_state(c, key.state(), None) {
        return;
    }
    let q = run(p, key.doc(), Mode::Read, false);
    let mut err = qerr(&q, true);
    if err.is_none() && !q.v2 && q.m.refs.is_empty() {
        err = Some(MSG_PATH_NOT_EXIST);
    }
    if let Some(e) = err {
        if e == MSG_INVALID_PATH || e == MSG_PATH_NOT_EXIST {
            c.null();
        } else {
            c.err(e);
        }
    } else if q.v2 {
        c.array(q.m.refs.len());
        for r in &q.m.refs {
            c.simple(type_name(r));
        }
    } else {
        c.simple(type_name(&q.m.refs[0]));
    }
}

fn cmd_arrindex(c: &C) {
    if c.argc < 4 || c.argc > 6 {
        return c.wrong_arity();
    }
    let p = c.a(2);
    let parse_i = |i: usize| -> Option<i64> { std::str::from_utf8(c.a(i)).ok()?.parse::<i64>().ok() };
    let (mut start, mut stop) = (0i64, 0i64);
    if c.argc > 4 {
        match parse_i(4) {
            Some(v) => start = v,
            None => return c.err(MSG_VALUE_NOT_INTEGER),
        }
    }
    if c.argc > 5 {
        match parse_i(5) {
            Some(v) => stop = v,
            None => return c.err(MSG_VALUE_NOT_INTEGER),
        }
    }
    let Some((_key, q)) = read_query(c, p, Some(MSG_KEY_NOT_FOUND)) else { return };
    if let Some(e) = legacy_check(&q, MASK_ARRAY, MSG_NOT_ARRAY) {
        return c.err(e);
    }
    let needle = match parse_value(c, c.a(3)) {
        Ok(t) => t,
        Err(e) => return c.err(e),
    };
    let nd = emit::emit_root_ref(&needle);
    let nref = doc_root(nd);
    if start < 0 {
        start = 0;
    }
    let ops: Vec<Option<i64>> = q
        .m
        .refs
        .iter()
        .map(|r| match cont(r) {
            Some(ct) if !is_object(&ct) => {
                let size = count(&ct) as i64;
                if size == 0 {
                    return Some(-1);
                }
                let mut stop = stop;
                if stop == 0 || stop == -1 {
                    stop = size;
                }
                if stop > size {
                    stop = size;
                }
                if start > stop {
                    return Some(-1);
                }
                for (i, (_, el)) in iter(&ct).enumerate() {
                    if i as i64 >= stop {
                        break;
                    }
                    if i as i64 >= start && refs_equal(&el, &nref) {
                        return Some(i as i64);
                    }
                }
                Some(-1)
            }
            _ => None,
        })
        .collect();
    reply_ops(c, &ops, q.v2, false);
    edit_free_doc(nd);
}

fn edit_free_doc(d: u64) {
    doc_free(d);
}

fn cmd_debug(c: &C) {
    if c.argc < 2 {
        return c.wrong_arity();
    }
    let sub = c.a(1);
    if sub.eq_ignore_ascii_case(b"MEMORY") {
        if c.argc != 3 && c.argc != 4 {
            return c.wrong_arity();
        }
        if c.argc == 3 {
            let Some(key) = Key::open(c, 2, false) else { return c.err(MSG_KEY_OPEN) };
            if !reply_key_state(c, key.state(), None) {
                c.int(8 + doc_mem_usage(key.doc()) as i64);
            }
            return;
        }
        let p = c.a(3);
        let Some(key) = Key::open(c, 2, false) else { return c.err(MSG_KEY_OPEN) };
        if reply_key_state(c, key.state(), None) {
            return;
        }
        let d = key.doc();
        let q = run(p, d, Mode::Read, true);
        if let Some(e) = qerr(&q, true) {
            return c.err(e);
        }
        if !q.v2 && q.m.refs.is_empty() {
            return c.err(MSG_PATH_NOT_EXIST);
        }
        let size_of = |i: usize| -> i64 {
            if q.m.locs[i].1 == 0 {
                8 + doc_mem_usage(d) as i64
            } else {
                ref_mem(&q.m.refs[i]) as i64
            }
        };
        if q.v2 {
            c.array(q.m.refs.len());
            for i in 0..q.m.refs.len() {
                c.int(size_of(i));
            }
        } else {
            c.int(size_of(0));
        }
        return;
    }
    if sub.eq_ignore_ascii_case(b"HELP") {
        c.array(1);
        c.simple(c"JSON.DEBUG MEMORY <key> [path] - report memory size (bytes).");
        return;
    }
    c.err(MSG_UNKNOWN_SUBCOMMAND);
}

/// Bytes a value occupies inside its document (JSON.DEBUG MEMORY with a path).
fn ref_mem(r: &Ref) -> usize {
    match scalar(r) {
        Some(Sc::Str(t)) | Some(Sc::Raw(t)) => t.bytes().len() + 8,
        Some(_) => 8,
        None => 8 + iter(&cont(r).unwrap()).map(|(_, v)| ref_mem(&v)).sum::<usize>(),
    }
}

// ---------------------------------------------------------------------------
// Write commands
// ---------------------------------------------------------------------------

/// Opens a key for a write and evaluates the path in UPDATE mode.
fn write_query(c: &C, p: &[u8], lenient: bool) -> Option<(Key, Query)> {
    let Some(key) = Key::open(c, 1, true) else {
        c.err(MSG_KEY_OPEN);
        return None;
    };
    if reply_key_state(c, key.state(), Some(MSG_KEY_NOT_FOUND)) {
        return None;
    }
    let q = run(p, key.doc(), Mode::Update, true);
    if let Some(e) = qerr(&q, lenient) {
        c.err(e);
        return None;
    }
    Some((key, q))
}

struct Num {
    int: Option<i64>,
    d: f64,
}

fn parse_number_arg(s: &[u8]) -> Option<Num> {
    let is_sp = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r');
    let (mut b, mut e) = (0, s.len());
    while b < e && is_sp(s[b]) {
        b += 1;
    }
    while e > b && is_sp(s[e - 1]) {
        e -= 1;
    }
    let t = &s[b..e];
    let k = num::lex_number(t)?;
    if k.s.len() != t.len() {
        return None;
    }
    if k.isint {
        if let (num::NumClass::Int(v), _) = num::classify(&k) {
            return Some(Num { int: Some(v), d: v as f64 });
        }
    }
    let d = num::parse_f64(t);
    if d.is_infinite() {
        return None;
    }
    Some(Num { int: None, d })
}

fn num_tape(res: &Res) -> Tape {
    let mut t = Tape::new();
    match res {
        Res::Int(v) => t.int(*v),
        Res::Dbl(d) => t.computed_double(*d),
        Res::None => {}
    }
    t
}

#[derive(Clone, Copy, Default)]
enum Res {
    #[default]
    None,
    Int(i64),
    Dbl(f64),
}

fn cmd_num(c: &C, mult: bool) {
    if c.argc != 4 {
        return c.wrong_arity();
    }
    let p = c.a(2);
    let Some(by) = parse_number_arg(c.a(3)) else {
        let s = c.a(3);
        if c.trusted() {
            if let Some(n) = s.iter().position(|&b| b == 0).and_then(|n| parse_number_arg(&s[..n])) {
                return num_apply(c, p, mult, n);
            }
        }
        return c.err(MSG_VALUE_NOT_NUMBER);
    };
    num_apply(c, p, mult, by)
}

fn num_apply(c: &C, p: &[u8], mult: bool, by: Num) {
    let Some((key, q)) = write_query(c, p, false) else { return };
    if let Some(e) = legacy_check(&q, MASK_NUMBER, MSG_NOT_NUMBER) {
        return c.err(e);
    }
    let mut res: Small<Res, 4> = Small::new();
    for r in &q.m.refs {
        if bit(jtype(r)) & MASK_NUMBER == 0 {
            res.push(Res::None);
            continue;
        }
        let s = scalar(r).unwrap();
        if let (Some(bi), Sc::Int(a)) = (by.int, &s) {
            let v = if mult { a.checked_mul(bi) } else { a.checked_add(bi) };
            if let Some(v) = v {
                res.push(Res::Int(v));
                continue;
            }
        }
        let a = scalar_to_f64(&s).unwrap();
        let v = if mult { a * by.d } else { a + by.d };
        if !v.is_finite() {
            return c.err(if mult { MSG_MULT_OVERFLOW } else { MSG_ADD_OVERFLOW });
        }
        res.push(Res::Dbl(v));
    }
    let mut d = key.doc();
    let before = d;
    for k in apply_order(&q.m) {
        if let Res::None = res[k] {
            continue;
        }
        let t = num_tape(&res[k]);
        edit::mutate(&mut d, q.m.loc(k), &Op::Replace(&t));
    }
    if d != before {
        key.store(d);
    }
    c.publish(if mult { c"json.nummultby" } else { c"json.numincrby" }, 1);
    let put = |out: &mut Vec<u8>, r: &Res| match r {
        Res::Int(v) => num::print_i64(*v, out),
        Res::Dbl(v) => num::print_f64(*v, out),
        Res::None => out.extend_from_slice(b"null"),
    };
    with_scratch(|out| {
        if q.v2 {
            out.push(b'[');
            for (i, r) in res.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                put(out, r);
            }
            out.push(b']');
        } else if let Some(r) = res.iter().rev().find(|r| !matches!(r, Res::None)) {
            put(out, r);
        }
        c.buf(out);
    });
}

fn cmd_strappend(c: &C) {
    if c.argc != 3 && c.argc != 4 {
        return c.wrong_arity();
    }
    let p: &[u8] = if c.argc == 4 { c.a(2) } else { b"." };
    let json = c.a(c.argc - 1);
    let Some((key, q)) = write_query(c, p, false) else { return };
    if let Some(e) = legacy_check(&q, MASK_STRING, MSG_NOT_STRING) {
        return c.err(e);
    }
    let v = match parse_value(c, json) {
        Ok(t) => t,
        Err(e) => return c.err(e),
    };
    let app: Vec<u8> = match tape_string(&v) {
        Some(s) => s,
        None => return c.err(MSG_VALUE_NOT_STRING),
    };
    let mut ops: Vec<Option<i64>> = Vec::with_capacity(q.m.refs.len());
    for r in &q.m.refs {
        match scalar(r) {
            Some(Sc::Str(t)) => ops.push(Some((t.bytes().len() + app.len()) as i64)),
            _ => ops.push(None),
        }
    }
    let mut d = key.doc();
    let before = d;
    for k in apply_order(&q.m) {
        if ops[k].is_some() {
            edit::mutate(&mut d, q.m.loc(k), &Op::StrAppend(&app));
        }
    }
    if d != before {
        key.store(d);
    }
    c.publish(c"json.strappend", 1);
    reply_ops(c, &ops, q.v2, true);
}

/// The decoded bytes of a tape that is one string.
fn tape_string(t: &Tape) -> Option<Vec<u8>> {
    if t.ent.len() == 1 && t.ent[0].ty == tape::T_STR {
        Some(t.text(&t.ent[0]).to_vec())
    } else {
        None
    }
}

fn cmd_toggle(c: &C) {
    if c.argc != 2 && c.argc != 3 {
        return c.wrong_arity();
    }
    let Some((key, q)) = write_query(c, optional_path(c), true) else { return };
    if let Some(e) = legacy_check(&q, MASK_BOOL, MSG_NOT_BOOL) {
        return c.err(e);
    }
    let mut ops: Small<Option<i64>, 4> = Small::new();
    for r in &q.m.refs {
        ops.push(match jtype(r) {
            JT::False => Some(1),
            JT::True => Some(0),
            _ => None,
        });
    }
    let mut d = key.doc();
    let before = d;
    for k in apply_order(&q.m) {
        if let Some(v) = ops[k] {
            let mut t = Tape::new();
            t.boolean(v != 0);
            edit::mutate(&mut d, q.m.loc(k), &Op::Replace(&t));
        }
    }
    if d != before {
        key.store(d);
    }
    c.publish(c"json.toggle", 1);
    if q.v2 {
        reply_ops(c, &ops, true, false);
    } else if let Some(v) = ops.iter().flatten().next() {
        c.buf(if *v != 0 { b"true" } else { b"false" });
    }
}

fn cmd_arrappend(c: &C) {
    if c.argc < 4 {
        return c.wrong_arity();
    }
    let p = c.a(2);
    let Some((key, q)) = write_query(c, p, false) else { return };
    let mut err = legacy_check(&q, MASK_ARRAY, MSG_NOT_ARRAY);
    let mut vals: Vec<Tape> = Vec::with_capacity(c.argc - 3);
    let md = max_depth(&q.m);
    if err.is_none() {
        for i in 3..c.argc {
            match parse_value(c, c.a(i)) {
                Ok(t) => {
                    if depth_exceeded(c, md + if c.trusted() { 1 } else { 0 }, t.depth) {
                        err = Some(MSG_DEPTH_LIMIT);
                        break;
                    }
                    vals.push(t);
                }
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
    }
    if let Some(e) = err {
        return c.err(e);
    }
    let n = vals.len() as i64;
    let mut ops: Vec<Option<i64>> = Vec::with_capacity(q.m.refs.len());
    let mut at: Vec<u32> = Vec::with_capacity(q.m.refs.len());
    for r in &q.m.refs {
        match cont(r) {
            Some(ct) if !is_object(&ct) => {
                let size = count(&ct);
                ops.push(Some(size as i64 + n));
                at.push(size);
            }
            _ => {
                ops.push(None);
                at.push(0);
            }
        }
    }
    let mut d = key.doc();
    let before = d;
    for k in apply_order(&q.m) {
        if ops[k].is_some() {
            edit::mutate(&mut d, q.m.loc(k), &Op::ArrInsert { index: at[k], vals: &vals });
        }
    }
    if d != before {
        key.store(d);
    }
    c.publish(c"json.arrappend", 1);
    reply_ops(c, &ops, q.v2, false);
}

fn cmd_arrpop(c: &C) {
    if c.argc < 2 || c.argc > 4 {
        return c.wrong_arity();
    }
    let p: &[u8] = if c.argc > 2 { c.a(2) } else { b"." };
    let mut index: i64 = -1;
    if c.argc > 3 {
        match std::str::from_utf8(c.a(3)).ok().and_then(|s| s.parse::<i64>().ok()) {
            Some(v) => index = v,
            None => return c.err(MSG_VALUE_NOT_INTEGER),
        }
    }
    let Some((key, q)) = write_query(c, p, false) else { return };
    if let Some(e) = legacy_check(&q, MASK_ARRAY, MSG_NOT_ARRAY) {
        return c.err(e);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut ends: Vec<usize> = Vec::with_capacity(q.m.refs.len());
    let mut at: Vec<Option<u32>> = Vec::with_capacity(q.m.refs.len());
    for r in &q.m.refs {
        let mut pick = None;
        if let Some(ct) = cont(r).filter(|ct| !is_object(ct)) {
            let size = count(&ct) as i64;
            if size > 0 {
                let mut a = if index < 0 { size + index } else { index };
                if a >= size {
                    a = size - 1;
                }
                if a < 0 {
                    a = 0;
                }
                if let Some(el) = array_get(&ct, a as u32) {
                    out.reserve(serialize_size_hint(&el));
                    serialize(&el, None, 0, &mut out);
                    pick = Some(a as u32);
                }
            }
        }
        at.push(pick);
        ends.push(out.len());
    }
    let mut d = key.doc();
    let before = d;
    for k in apply_order(&q.m) {
        if let Some(a) = at[k] {
            edit::mutate(&mut d, q.m.loc(k), &Op::RemoveChild(Step { pos: a, keyid: 0 }));
        }
    }
    if d != before {
        key.store(d);
    }
    c.publish(c"json.arrpop", 1);
    let slice = |i: usize| -> Option<&[u8]> {
        let from = if i == 0 { 0 } else { ends[i - 1] };
        if ends[i] == from {
            None
        } else {
            Some(&out[from..ends[i]])
        }
    };
    if q.v2 {
        c.array(ends.len());
        for i in 0..ends.len() {
            match slice(i) {
                Some(b) => c.buf(b),
                None => c.null(),
            }
        }
    } else {
        match (0..ends.len()).find_map(slice) {
            Some(b) => c.buf(b),
            None => c.null(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Clr {
    Nothing,
    Arr,
    Obj,
    Bool,
    Str,
    Int,
    Dbl,
}

/// What clearing the value does. Decided before any change: a reference does
/// not survive a change to its document.
fn clear_action(r: &Ref) -> Clr {
    match scalar(r) {
        None => {
            let ct = cont(r).unwrap();
            if count(&ct) == 0 {
                Clr::Nothing
            } else if is_object(&ct) {
                Clr::Obj
            } else {
                Clr::Arr
            }
        }
        Some(Sc::True) => Clr::Bool,
        Some(Sc::Str(t)) => if t.bytes().is_empty() { Clr::Nothing } else { Clr::Str },
        Some(Sc::Int(v)) => if v != 0 { Clr::Int } else { Clr::Nothing },
        Some(s @ (Sc::Dbl(_) | Sc::Dec(..) | Sc::Raw(_))) => {
            if scalar_to_f64(&s).map(|d| d != 0.0).unwrap_or(false) {
                Clr::Dbl
            } else {
                Clr::Nothing
            }
        }
        _ => Clr::Nothing,
    }
}

fn cmd_clear(c: &C) {
    if c.argc != 2 && c.argc != 3 {
        return c.wrong_arity();
    }
    let Some((key, q)) = write_query(c, optional_path(c), false) else { return };
    let acts: Vec<Clr> = q.m.refs.iter().map(clear_action).collect();
    let cleared = acts.iter().filter(|a| **a != Clr::Nothing).count() as i64;
    let mut d = key.doc();
    let before = d;
    for k in apply_order(&q.m) {
        let loc = q.m.loc(k);
        let mut t = Tape::new();
        match acts[k] {
            Clr::Nothing => continue,
            Clr::Arr => {
                edit::mutate(&mut d, loc, &Op::ArrTrim { start: 0, count: 0 });
                continue;
            }
            Clr::Obj => {
                let _ = t.open(true, true);
                t.close();
            }
            Clr::Bool => t.boolean(false),
            Clr::Str => t.string(b"", true),
            Clr::Int => t.int(0),
            Clr::Dbl => t.computed_double(0.0),
        }
        edit::mutate(&mut d, loc, &Op::Replace(&t));
    }
    if d != before {
        key.store(d);
    }
    c.publish(c"json.clear", 1);
    c.int(cleared);
}

fn cmd_del(c: &C) {
    if c.argc != 2 && c.argc != 3 {
        return c.wrong_arity();
    }
    let p = optional_path(c);
    let Some(key) = Key::open(c, 1, true) else { return c.err(MSG_KEY_OPEN) };
    match key.state() {
        KS::Wrong => return c.err(MSG_NOT_DOC_KEY),
        KS::Missing => return c.int(0),
        KS::Doc => {}
    }
    if p == b"." || p == b"$" {
        key.delete();
        c.publish(c"json.del", 1);
        return c.int(1);
    }
    let mut d = key.doc();
    let q = run(p, d, Mode::Delete, true);
    let mut err = qerr(&q, false);
    if err.is_none() && !q.v2 && q.m.refs.is_empty() {
        err = Some(MSG_PATH_NOT_EXIST);
    }
    if let Some(e) = err {
        if e == MSG_INVALID_PATH || e == MSG_PATH_NOT_EXIST {
            return c.int(0);
        }
        return c.err(e);
    }
    let before = d;
    let mut deleted = 0;
    for k in apply_order(&q.m) {
        let loc = q.m.loc(k);
        let Some((last, parent)) = loc.split_last() else { continue };
        edit::mutate(&mut d, parent, &Op::RemoveChild(*last));
        deleted += 1;
    }
    if d != before {
        key.store(d);
    }
    c.publish(c"json.del", 1);
    c.int(deleted);
}

fn cmd_set(c: &C) {
    if c.argc != 4 && c.argc != 5 {
        return c.wrong_arity();
    }
    let p = c.a(2);
    let json = c.a(3);
    let (mut nx, mut xx) = (false, false);
    if c.argc == 5 {
        let o = c.a(4);
        if o.eq_ignore_ascii_case(b"NX") {
            nx = true;
        } else if o.eq_ignore_ascii_case(b"XX") {
            xx = true;
        } else {
            return c.err(MSG_COMMAND_SYNTAX);
        }
    }
    let Some(key) = Key::open(c, 1, true) else { return c.err(MSG_KEY_OPEN) };
    let ks = key.state();
    let is_new = ks == KS::Missing;
    let is_root = p == b"." || p == b"$";
    if ks == KS::Wrong {
        return c.err(MSG_NOT_DOC_KEY);
    }
    if is_new && !is_root {
        return c.err(MSG_NEW_KEY_NOT_ROOT);
    }
    if if is_new { xx } else { is_root && nx } {
        return c.null();
    }
    if is_root {
        let t = match parse_value(c, json) {
            Ok(t) => t,
            Err(e) => return c.err(e),
        };
        key.set_new(emit::emit_root(t));
        c.publish(c"json.set", 1);
        return c.simple(c"OK");
    }
    let mut d = key.doc();
    let before = d;
    let q = run(p, d, Mode::Insert, true);
    if let Some(e) = qerr(&q, false) {
        return c.err(e);
    }
    if (nx && !q.m.refs.is_empty()) || (xx && !q.m.inserts.is_empty()) {
        return c.null();
    }
    let t = match parse_value(c, json) {
        Ok(t) => t,
        Err(e) => return c.err(e),
    };
    if depth_exceeded(c, max_depth(&q.m), t.depth) {
        return c.err(MSG_DEPTH_LIMIT);
    }
    // New members first, so every parent locator still resolves.
    for i in 0..q.m.inserts.len() {
        let parent = q.m.insert_parent(i);
        let name = &q.m.inserts[i].2;
        if q.m.inserts.len() > 1 {
            if let Some(r) = resolve(d, parent) {
                if let Some(ct) = cont(&r) {
                    if let Some(id) = keys::find(name) {
                        if object_get(&ct, id).is_some() {
                            continue;
                        }
                    }
                }
            } else {
                continue;
            }
        }
        edit::mutate(&mut d, parent, &Op::ObjAdd { name, val: &t });
    }
    if !q.m.refs.is_empty() {
        let order = apply_order(&q.m);
        if order.len() == 1 {
            edit::mutate(&mut d, q.m.loc(order[0]), &Op::Replace(&t));
        } else {
            // skip matches that lie inside another match (replaced with it)
            let mut asc: Vec<usize> = order.to_vec();
            asc.reverse();
            let mut keep = vec![true; q.m.refs.len()];
            let mut last: Option<usize> = None;
            for &i in &asc {
                if let Some(l) = last {
                    let (a, b) = (q.m.loc(l), q.m.loc(i));
                    if b.len() > a.len() && &b[..a.len()] == a {
                        keep[i] = false;
                        continue;
                    }
                }
                last = Some(i);
            }
            for &k in order.iter() {
                if keep[k] {
                    edit::mutate(&mut d, q.m.loc(k), &Op::Replace(&t));
                }
            }
        }
    }
    if d != before {
        key.store(d);
    }
    c.publish(c"json.set", 1);
    c.simple(c"OK");
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

macro_rules! command {
    ($name:ident, $body:expr) => {
        unsafe extern "C" fn $name(ctx: *mut RedisModuleCtx, argv: *mut *mut RedisModuleString, argc: c_int) -> c_int {
            let c = C { ctx, argv, argc: argc as usize };
            #[allow(clippy::redundant_closure_call)]
            ($body)(&c);
            Status::Ok as c_int
        }
    };
}

command!(json_set, |c: &C| cmd_set(c));
command!(json_get, |c: &C| cmd_get(c));
command!(json_mget, |c: &C| cmd_mget(c));
command!(json_del, |c: &C| cmd_del(c));
command!(json_type, |c: &C| cmd_type(c));
command!(json_numincrby, |c: &C| cmd_num(c, false));
command!(json_nummultby, |c: &C| cmd_num(c, true));
command!(json_strappend, |c: &C| cmd_strappend(c));
command!(json_strlen, |c: &C| cmd_length(c, MASK_STRING, MSG_NOT_STRING));
command!(json_arrappend, |c: &C| cmd_arrappend(c));
command!(json_arrlen, |c: &C| cmd_length(c, MASK_ARRAY, MSG_NOT_ARRAY));
command!(json_arrpop, |c: &C| cmd_arrpop(c));
command!(json_arrindex, |c: &C| cmd_arrindex(c));
command!(json_objlen, |c: &C| cmd_length(c, MASK_OBJECT, MSG_NOT_OBJECT));
command!(json_objkeys, |c: &C| cmd_objkeys(c));
command!(json_toggle, |c: &C| cmd_toggle(c));
command!(json_clear, |c: &C| cmd_clear(c));
command!(json_debug, |c: &C| cmd_debug(c));

type CmdFn = unsafe extern "C" fn(*mut RedisModuleCtx, *mut *mut RedisModuleString, c_int) -> c_int;

pub fn register(ctx: *mut RedisModuleCtx) -> valkey_module::Status {
    TYPE_PTR.store(*crate::JSON_TYPE.raw_type.borrow(), Ordering::Relaxed);
    let cmds: &[(&str, CmdFn, &str, i32, i32, i32)] = &[
        ("JSON.SET", json_set, "write deny-oom", 1, 1, 1),
        ("JSON.GET", json_get, "readonly", 1, 1, 1),
        ("JSON.MGET", json_mget, "readonly", 1, -2, 1),
        ("JSON.DEL", json_del, "write", 1, 1, 1),
        ("JSON.TYPE", json_type, "readonly", 1, 1, 1),
        ("JSON.NUMINCRBY", json_numincrby, "write deny-oom", 1, 1, 1),
        ("JSON.NUMMULTBY", json_nummultby, "write deny-oom", 1, 1, 1),
        ("JSON.STRAPPEND", json_strappend, "write deny-oom", 1, 1, 1),
        ("JSON.STRLEN", json_strlen, "readonly", 1, 1, 1),
        ("JSON.ARRAPPEND", json_arrappend, "write deny-oom", 1, 1, 1),
        ("JSON.ARRLEN", json_arrlen, "readonly", 1, 1, 1),
        ("JSON.ARRPOP", json_arrpop, "write", 1, 1, 1),
        ("JSON.ARRINDEX", json_arrindex, "readonly", 1, 1, 1),
        ("JSON.OBJLEN", json_objlen, "readonly", 1, 1, 1),
        ("JSON.OBJKEYS", json_objkeys, "readonly", 1, 1, 1),
        ("JSON.TOGGLE", json_toggle, "write", 1, 1, 1),
        ("JSON.CLEAR", json_clear, "write", 1, 1, 1),
        ("JSON.DEBUG", json_debug, "readonly", 2, 2, 1),
    ];
    for (name, f, flags, a, b, s) in cmds {
        let n = CString::new(*name).unwrap();
        let fl = CString::new(*flags).unwrap();
        let rc = unsafe { raw::RedisModule_CreateCommand.unwrap()(ctx, n.as_ptr(), Some(*f), fl.as_ptr(), *a, *b, *s) };
        if rc == Status::Err as c_int {
            return valkey_module::Status::Err;
        }
    }
    valkey_module::Status::Ok
}
