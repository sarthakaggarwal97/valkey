mod path;

use path::{get, get_mut, parse, select, Path, Pk, Seg};
use simd_json::prelude::*;
use simd_json::{OwnedValue as V, StaticNode as S};
use std::os::raw::{c_int, c_void};
use valkey_module::alloc::ValkeyAlloc;
use valkey_module::native_types::ValkeyType;
use valkey_module::{
    raw, valkey_module, Context, ValkeyError, ValkeyResult, ValkeyString, ValkeyValue,
};

// Native type names must be exactly 9 characters.
static JSON_TYPE: ValkeyType = ValkeyType::new(
    "RustJSON1",
    1,
    raw::RedisModuleTypeMethods {
        version: raw::REDISMODULE_TYPE_METHOD_VERSION as u64,
        rdb_load: Some(rdb_load),
        rdb_save: Some(rdb_save),
        aof_rewrite: None,
        free: Some(free),
        digest: None,
        mem_usage: Some(mem_usage),
        aux_load: None,
        aux_save: None,
        aux_save2: None,
        aux_save_triggers: 0,
        free_effort: None,
        unlink: None,
        copy: Some(copy),
        defrag: None,
        copy2: None,
        free_effort2: None,
        mem_usage2: None,
        unlink2: None,
    },
);

fn encode(v: &V) -> Vec<u8> {
    let mut b = Vec::new();
    let _ = v.write(&mut b);
    b
}

fn parse_json(b: &[u8]) -> Result<V, ValkeyError> {
    let mut buf = b.to_vec();
    simd_json::to_owned_value(&mut buf)
        .map_err(|e| ValkeyError::String(format!("ERR invalid JSON: {e}")))
}

unsafe extern "C" fn free(value: *mut c_void) {
    drop(Box::from_raw(value.cast::<V>()));
}

unsafe extern "C" fn rdb_save(rdb: *mut raw::RedisModuleIO, value: *mut c_void) {
    let v = &*value.cast::<V>();
    raw::save_slice(rdb, &encode(v));
}

unsafe extern "C" fn rdb_load(rdb: *mut raw::RedisModuleIO, _encver: c_int) -> *mut c_void {
    let Ok(buf) = raw::load_string_buffer(rdb) else {
        return std::ptr::null_mut();
    };
    match parse_json(buf.as_ref()) {
        Ok(v) => Box::into_raw(Box::new(v)).cast(),
        Err(_) => std::ptr::null_mut(),
    }
}

unsafe extern "C" fn copy(
    _from: *mut raw::RedisModuleString,
    _to: *mut raw::RedisModuleString,
    value: *const c_void,
) -> *mut c_void {
    Box::into_raw(Box::new((*value.cast::<V>()).clone())).cast()
}

fn mem(v: &V) -> usize {
    let base = std::mem::size_of::<V>();
    base + match v {
        V::String(s) => s.capacity(),
        V::Array(a) => a.capacity() * base + a.iter().map(|x| mem(x) - base).sum::<usize>(),
        V::Object(m) => m.iter().map(|(k, x)| k.capacity() + 24 + mem(x)).sum(),
        _ => 0,
    }
}

unsafe extern "C" fn mem_usage(value: *const c_void) -> usize {
    mem(&*value.cast::<V>())
}

// ---------- helpers ----------

fn err<T>(m: &str) -> Result<T, ValkeyError> {
    Err(ValkeyError::String(format!("ERR {m}")))
}

fn p_arg(a: &ValkeyString) -> Result<Path, ValkeyError> {
    parse(&a.to_string_lossy()).map_err(ValkeyError::String)
}

fn path_or(args: &[ValkeyString], i: usize) -> Result<Path, ValkeyError> {
    match args.get(i) {
        Some(a) => p_arg(a),
        None => parse(".").map_err(ValkeyError::String),
    }
}

fn type_name(v: &V) -> &'static str {
    match v {
        V::Static(S::Null) => "null",
        V::Static(S::Bool(_)) => "boolean",
        V::Static(S::I64(_)) | V::Static(S::U64(_)) => "integer",
        V::Static(S::F64(_)) => "number",
        V::String(_) => "string",
        V::Array(_) => "array",
        V::Object(_) => "object",
    }
}

/// Turn per-match results into a reply: array for `$` paths, first match for legacy.
fn finish(p: &Path, items: Vec<Option<ValkeyValue>>) -> ValkeyResult {
    if p.legacy {
        return match items.into_iter().next() {
            None => err("Path does not exist"),
            Some(None) => err("wrong type of path value"),
            Some(Some(v)) => Ok(v),
        };
    }
    Ok(ValkeyValue::Array(
        items.into_iter().map(|i| i.unwrap_or(ValkeyValue::Null)).collect(),
    ))
}

fn join<'a>(it: impl Iterator<Item = Option<&'a V>>) -> Vec<u8> {
    let mut b = vec![b'['];
    for (n, v) in it.enumerate() {
        if n > 0 {
            b.push(b',');
        }
        match v {
            Some(v) => {
                let _ = v.write(&mut b);
            }
            None => b.extend_from_slice(b"null"),
        }
    }
    b.push(b']');
    b
}

fn matches_of<'a>(root: &'a V, p: &Path) -> Vec<&'a V> {
    select(root, &p.segs).iter().filter_map(|x| get(root, x)).collect()
}

/// Read-only command: `key [path]`, `f` maps each matched node to a reply value.
fn read_cmd(
    ctx: &Context,
    args: Vec<ValkeyString>,
    f: impl Fn(&V) -> Option<ValkeyValue>,
) -> ValkeyResult {
    if args.len() < 2 || args.len() > 3 {
        return Err(ValkeyError::WrongArity);
    }
    let p = path_or(&args, 2)?;
    let key = ctx.open_key(&args[1]);
    let Some(root) = key.get_value::<V>(&JSON_TYPE)? else {
        return Ok(ValkeyValue::Null);
    };
    finish(&p, matches_of(root, &p).into_iter().map(f).collect())
}

/// Write command: `f` mutates each matched node and returns its reply (None = type mismatch).
fn write_cmd(
    ctx: &Context,
    key: &ValkeyString,
    p: &Path,
    mut f: impl FnMut(&mut V) -> Option<ValkeyValue>,
) -> ValkeyResult {
    let k = ctx.open_key_writable(key);
    let Some(root) = k.get_value::<V>(&JSON_TYPE)? else {
        return err("could not perform this operation on a key that doesn't exist");
    };
    let paths = select(root, &p.segs);
    let mut items: Vec<Option<ValkeyValue>> = Vec::with_capacity(paths.len());
    for x in &paths {
        if let Some(n) = get_mut(root, x) {
            items.push(f(n));
        }
    }
    if items.iter().any(|i| i.is_some()) {
        ctx.replicate_verbatim();
    }
    finish(p, items)
}

fn int(n: usize) -> Option<ValkeyValue> {
    Some(ValkeyValue::Integer(n as i64))
}

// ---------- commands ----------

fn json_set(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 4 || args.len() > 5 {
        return Err(ValkeyError::WrongArity);
    }
    let p = p_arg(&args[2])?;
    let (mut nx, mut xx) = (false, false);
    if let Some(o) = args.get(4) {
        match o.to_string_lossy().to_ascii_uppercase().as_str() {
            "NX" => nx = true,
            "XX" => xx = true,
            _ => return err("syntax error"),
        }
    }
    let val = parse_json(args[3].as_slice())?;
    let key = ctx.open_key_writable(&args[1]);
    let cur = key.get_value::<V>(&JSON_TYPE)?;
    if p.segs.is_empty() {
        if (nx && cur.is_some()) || (xx && cur.is_none()) {
            return Ok(ValkeyValue::Null);
        }
        match cur {
            Some(r) => *r = val,
            None => key.set_value(&JSON_TYPE, val)?,
        }
        ctx.replicate_verbatim();
        return Ok(ValkeyValue::SimpleStringStatic("OK"));
    }
    let Some(root) = cur else {
        return err("new objects must be created at the root");
    };
    let existing = select(root, &p.segs);
    if (nx && !existing.is_empty()) || (xx && existing.is_empty()) {
        return Ok(ValkeyValue::Null);
    }
    let mut done = false;
    for x in &existing {
        if let Some(t) = get_mut(root, x) {
            *t = val.clone();
            done = true;
        }
    }
    // Last segment is a plain key that does not exist yet: insert it into each parent object.
    if existing.is_empty() {
        if let Some((Seg::Child(name), prefix)) = p.segs.split_last() {
            for x in select(root, prefix) {
                if let Some(V::Object(m)) = get_mut(root, &x) {
                    m.insert(name.clone(), val.clone());
                    done = true;
                }
            }
        }
    }
    if !done {
        return Ok(ValkeyValue::Null);
    }
    ctx.replicate_verbatim();
    Ok(ValkeyValue::SimpleStringStatic("OK"))
}

fn json_get(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 2 {
        return Err(ValkeyError::WrongArity);
    }
    let mut paths = Vec::new();
    for a in &args[2..] {
        let s = a.to_string_lossy();
        // formatting options are accepted and ignored (compact output only)
        if matches!(s.to_ascii_uppercase().as_str(), "INDENT" | "NEWLINE" | "SPACE" | "NOESCAPE") {
            continue;
        }
        paths.push((s.to_string(), parse(&s).map_err(ValkeyError::String)?));
    }
    if paths.is_empty() {
        paths.push((".".into(), parse(".").map_err(ValkeyError::String)?));
    }
    let key = ctx.open_key(&args[1]);
    let Some(root) = key.get_value::<V>(&JSON_TYPE)? else {
        return Ok(ValkeyValue::Null);
    };
    let one = |p: &Path| -> Result<Vec<u8>, ValkeyError> {
        let m = matches_of(root, p);
        if p.legacy {
            match m.first() {
                Some(v) => Ok(encode(v)),
                None => err("Path does not exist"),
            }
        } else {
            Ok(join(m.into_iter().map(Some)))
        }
    };
    if paths.len() == 1 {
        return Ok(ValkeyValue::StringBuffer(one(&paths[0].1)?));
    }
    let mut out = vec![b'{'];
    for (n, (s, p)) in paths.iter().enumerate() {
        if n > 0 {
            out.push(b',');
        }
        let _ = V::String(s.clone()).write(&mut out);
        out.push(b':');
        out.extend(one(p)?);
    }
    out.push(b'}');
    Ok(ValkeyValue::StringBuffer(out))
}

fn json_del(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 2 || args.len() > 3 {
        return Err(ValkeyError::WrongArity);
    }
    let p = path_or(&args, 2)?;
    let key = ctx.open_key_writable(&args[1]);
    let Some(root) = key.get_value::<V>(&JSON_TYPE)? else {
        return Ok(ValkeyValue::Integer(0));
    };
    if p.segs.is_empty() {
        key.delete()?;
        ctx.replicate_verbatim();
        return Ok(ValkeyValue::Integer(1));
    }
    let mut paths = select(root, &p.segs);
    // Reverse document order: later siblings and children go first, so earlier indexes stay valid.
    paths.reverse();
    let mut n = 0;
    for x in paths {
        let Some((last, parent)) = x.split_last() else { continue };
        match (get_mut(root, parent), last) {
            (Some(V::Object(m)), Pk::K(k)) => n += m.remove(k.as_str()).is_some() as i64,
            (Some(V::Array(a)), Pk::I(i)) if *i < a.len() => {
                a.remove(*i);
                n += 1;
            }
            _ => {}
        }
    }
    if n > 0 {
        ctx.replicate_verbatim();
    }
    Ok(ValkeyValue::Integer(n))
}

fn json_type(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    read_cmd(ctx, args, |v| Some(ValkeyValue::BulkString(type_name(v).into())))
}

fn json_strlen(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    read_cmd(ctx, args, |v| match v {
        V::String(s) => Some(ValkeyValue::Integer(s.chars().count() as i64)),
        _ => None,
    })
}

fn json_arrlen(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    read_cmd(ctx, args, |v| match v {
        V::Array(a) => Some(ValkeyValue::Integer(a.len() as i64)),
        _ => None,
    })
}

fn json_objlen(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    read_cmd(ctx, args, |v| match v {
        V::Object(m) => Some(ValkeyValue::Integer(m.len() as i64)),
        _ => None,
    })
}

fn json_objkeys(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    read_cmd(ctx, args, |v| match v {
        V::Object(m) => Some(ValkeyValue::Array(
            m.keys().map(|k| ValkeyValue::BulkString(k.clone())).collect(),
        )),
        _ => None,
    })
}

fn json_numincrby(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() != 4 {
        return Err(ValkeyError::WrongArity);
    }
    let p = p_arg(&args[2])?;
    let inc = match parse_json(args[3].as_slice())? {
        V::Static(n @ (S::I64(_) | S::U64(_) | S::F64(_))) => n,
        _ => return err("expected a number"),
    };
    // Results are collected as JSON text so `$` replies are one bulk string like `[7.5]`.
    let mut results: Vec<Option<V>> = Vec::new();
    let r = write_cmd(ctx, &args[1], &p, |v| {
        let V::Static(cur) = v else {
            results.push(None);
            return None;
        };
        let new = match (&*cur, &inc) {
            (S::I64(a), S::I64(b)) => a
                .checked_add(*b)
                .map(S::I64)
                .unwrap_or(S::F64(*a as f64 + *b as f64)),
            _ => S::F64(cur.cast_f64().unwrap_or(0.0) + inc.cast_f64().unwrap_or(0.0)),
        };
        *v = V::Static(new);
        results.push(Some(v.clone()));
        Some(ValkeyValue::Null)
    })?;
    drop(r);
    if p.legacy {
        return match results.into_iter().next() {
            None => err("Path does not exist"),
            Some(None) => err("wrong type of path value"),
            Some(Some(v)) => Ok(ValkeyValue::StringBuffer(encode(&v))),
        };
    }
    Ok(ValkeyValue::StringBuffer(join(results.iter().map(|i| i.as_ref()))))
}

fn json_strappend(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() != 4 {
        return Err(ValkeyError::WrongArity);
    }
    let p = p_arg(&args[2])?;
    let V::String(add) = parse_json(args[3].as_slice())? else {
        return err("expected a JSON string");
    };
    write_cmd(ctx, &args[1], &p, |v| match v {
        V::String(s) => {
            s.push_str(&add);
            int(s.chars().count())
        }
        _ => None,
    })
}

fn json_arrappend(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 4 {
        return Err(ValkeyError::WrongArity);
    }
    let p = p_arg(&args[2])?;
    let vals = args[3..]
        .iter()
        .map(|a| parse_json(a.as_slice()))
        .collect::<Result<Vec<_>, _>>()?;
    write_cmd(ctx, &args[1], &p, |v| match v {
        V::Array(a) => {
            a.extend(vals.iter().cloned());
            int(a.len())
        }
        _ => None,
    })
}

fn json_arrinsert(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 5 {
        return Err(ValkeyError::WrongArity);
    }
    let p = p_arg(&args[2])?;
    let idx = args[3].parse_integer()?;
    let vals = args[4..]
        .iter()
        .map(|a| parse_json(a.as_slice()))
        .collect::<Result<Vec<_>, _>>()?;
    write_cmd(ctx, &args[1], &p, |v| match v {
        V::Array(a) => {
            let i = if idx < 0 { a.len() as i64 + idx } else { idx };
            if i < 0 || i > a.len() as i64 {
                return None;
            }
            let tail = a.split_off(i as usize);
            a.extend(vals.iter().cloned());
            a.extend(tail);
            int(a.len())
        }
        _ => None,
    })
}

fn json_arrpop(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 2 || args.len() > 4 {
        return Err(ValkeyError::WrongArity);
    }
    let p = path_or(&args, 2)?;
    let idx = match args.get(3) {
        Some(a) => a.parse_integer()?,
        None => -1,
    };
    write_cmd(ctx, &args[1], &p, |v| match v {
        V::Array(a) if a.is_empty() => Some(ValkeyValue::Null),
        V::Array(a) => {
            let last = a.len() as i64 - 1;
            let i = if idx < 0 { (last + 1 + idx).max(0) } else { idx.min(last) };
            Some(ValkeyValue::StringBuffer(encode(&a.remove(i as usize))))
        }
        _ => None,
    })
}

fn json_toggle(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() != 3 {
        return Err(ValkeyError::WrongArity);
    }
    let p = p_arg(&args[2])?;
    write_cmd(ctx, &args[1], &p, |v| match v {
        V::Static(S::Bool(b)) => {
            *b = !*b;
            int(*b as usize)
        }
        _ => None,
    })
}

fn json_clear(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 2 || args.len() > 3 {
        return Err(ValkeyError::WrongArity);
    }
    let p = path_or(&args, 2)?;
    let key = ctx.open_key_writable(&args[1]);
    let Some(root) = key.get_value::<V>(&JSON_TYPE)? else {
        return Ok(ValkeyValue::Integer(0));
    };
    let mut n = 0;
    for x in select(root, &p.segs) {
        match get_mut(root, &x) {
            Some(V::Array(a)) if !a.is_empty() => {
                a.clear();
                n += 1;
            }
            Some(V::Object(m)) if !m.is_empty() => {
                m.clear();
                n += 1;
            }
            Some(v @ V::Static(S::I64(_) | S::U64(_) | S::F64(_))) => {
                *v = V::Static(S::I64(0));
                n += 1;
            }
            _ => {}
        }
    }
    if n > 0 {
        ctx.replicate_verbatim();
    }
    Ok(ValkeyValue::Integer(n))
}

fn json_mget(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    if args.len() < 3 {
        return Err(ValkeyError::WrongArity);
    }
    let p = p_arg(&args[args.len() - 1])?;
    let mut out = Vec::new();
    for k in &args[1..args.len() - 1] {
        let key = ctx.open_key(k);
        let r = match key.get_value::<V>(&JSON_TYPE) {
            Ok(Some(root)) => {
                let m = matches_of(root, &p);
                if p.legacy {
                    m.first()
                        .map(|v| ValkeyValue::StringBuffer(encode(v)))
                        .unwrap_or(ValkeyValue::Null)
                } else {
                    ValkeyValue::StringBuffer(join(m.into_iter().map(Some)))
                }
            }
            _ => ValkeyValue::Null,
        };
        out.push(r);
    }
    Ok(ValkeyValue::Array(out))
}

fn json_debug(ctx: &Context, args: Vec<ValkeyString>) -> ValkeyResult {
    let sub = args
        .get(1)
        .map(|a| a.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default();
    match (sub.as_str(), args.len()) {
        ("MEMORY", 3 | 4) => {
            let key = ctx.open_key(&args[2]);
            match key.get_value::<V>(&JSON_TYPE)? {
                Some(root) => {
                    let p = path_or(&args, 3)?;
                    let n = matches_of(root, &p).first().map(|v| mem(v)).unwrap_or(0);
                    Ok(ValkeyValue::Integer(n as i64))
                }
                None => Ok(ValkeyValue::Integer(0)),
            }
        }
        ("HELP", _) => Ok(ValkeyValue::Array(vec![ValkeyValue::SimpleStringStatic(
            "JSON.DEBUG MEMORY <key> [path]",
        )])),
        _ => Err(ValkeyError::WrongArity),
    }
}

valkey_module! {
    name: "json",
    version: 2,
    allocator: (ValkeyAlloc, ValkeyAlloc),
    data_types: [JSON_TYPE],
    commands: [
        ["JSON.SET", json_set, "write deny-oom", 1, 1, 1],
        ["JSON.GET", json_get, "readonly", 1, 1, 1],
        ["JSON.DEL", json_del, "write", 1, 1, 1],
        ["JSON.TYPE", json_type, "readonly", 1, 1, 1],
        ["JSON.NUMINCRBY", json_numincrby, "write deny-oom", 1, 1, 1],
        ["JSON.STRAPPEND", json_strappend, "write deny-oom", 1, 1, 1],
        ["JSON.STRLEN", json_strlen, "readonly", 1, 1, 1],
        ["JSON.ARRAPPEND", json_arrappend, "write deny-oom", 1, 1, 1],
        ["JSON.ARRLEN", json_arrlen, "readonly", 1, 1, 1],
        ["JSON.ARRINSERT", json_arrinsert, "write deny-oom", 1, 1, 1],
        ["JSON.ARRPOP", json_arrpop, "write", 1, 1, 1],
        ["JSON.OBJLEN", json_objlen, "readonly", 1, 1, 1],
        ["JSON.OBJKEYS", json_objkeys, "readonly", 1, 1, 1],
        ["JSON.MGET", json_mget, "readonly", 1, -2, 1],
        ["JSON.TOGGLE", json_toggle, "write", 1, 1, 1],
        ["JSON.CLEAR", json_clear, "write", 1, 1, 1],
        ["JSON.DEBUG", json_debug, "readonly", 2, 2, 1],
    ],
}
