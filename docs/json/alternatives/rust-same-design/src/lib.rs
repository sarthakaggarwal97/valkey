//! Rust JSON module v3: the storage design of the built-in C JSON engine
//! (packed nodes, shared key table, typed arrays, compiled path cache, O(1)
//! memory accounting, in-place mutation) behind the valkey-json command set.

pub mod alloc;
pub mod edit;
pub mod emit;
pub mod format;
pub mod keys;
pub mod num;
pub mod path;
pub mod read;
pub mod small;
pub mod tape;

mod cmds;

use std::os::raw::{c_char, c_int, c_void};
use valkey_module::alloc::ValkeyAlloc;
use valkey_module::native_types::ValkeyType;
use valkey_module::{raw, valkey_module, Context, Status, ValkeyString};

pub const JSON_TYPE_ENCVER: c_int = 3;

pub static JSON_TYPE: ValkeyType = ValkeyType::new(
    "RustJSON3",
    JSON_TYPE_ENCVER,
    raw::RedisModuleTypeMethods {
        version: raw::REDISMODULE_TYPE_METHOD_VERSION as u64,
        rdb_load: Some(type_rdb_load),
        rdb_save: Some(type_rdb_save),
        aof_rewrite: Some(type_aof_rewrite),
        free: Some(type_free),
        digest: None,
        mem_usage: Some(type_mem_usage),
        aux_load: None,
        aux_save: None,
        aux_save2: None,
        aux_save_triggers: 0,
        free_effort: Some(type_free_effort),
        unlink: None,
        copy: Some(type_copy),
        defrag: None,
        copy2: None,
        free_effort2: None,
        mem_usage2: None,
        unlink2: None,
    },
);

/// Depth limit for stored documents loaded from RDB / replication.
pub const LOAD_DEPTH_LIMIT: u32 = 1024;

unsafe extern "C" fn type_free(value: *mut c_void) {
    read::doc_free(value as usize as u64);
}

/// O(1): the document's total is cached in its root.
unsafe extern "C" fn type_mem_usage(value: *const c_void) -> usize {
    read::doc_mem_usage(value as usize as u64)
}

/// The server frees a value in the background when this is above its
/// lazyfree threshold: the number of heap nodes (1 for a non-spine root).
unsafe extern "C" fn type_free_effort(_key: *mut raw::RedisModuleString, value: *const c_void) -> usize {
    read::doc_free_effort(value as usize as u64)
}

unsafe extern "C" fn type_copy(
    _from: *mut raw::RedisModuleString,
    _to: *mut raw::RedisModuleString,
    value: *const c_void,
) -> *mut c_void {
    edit::doc_copy(value as usize as u64) as usize as *mut c_void
}

fn doc_text(d: u64) -> Vec<u8> {
    let r = read::doc_root(d);
    let mut out = Vec::with_capacity(read::serialize_size_hint(&r));
    read::serialize(&r, None, 0, &mut out);
    out
}

/// Can run on a save thread (forkless save): it only reads the document.
unsafe extern "C" fn type_rdb_save(rdb: *mut raw::RedisModuleIO, value: *mut c_void) {
    let text = doc_text(value as usize as u64);
    raw::RedisModule_SaveStringBuffer.unwrap()(rdb, text.as_ptr() as *const c_char, text.len());
}

unsafe extern "C" fn type_rdb_load(rdb: *mut raw::RedisModuleIO, encver: c_int) -> *mut c_void {
    if encver != JSON_TYPE_ENCVER {
        return std::ptr::null_mut();
    }
    let mut len: usize = 0;
    let p = raw::RedisModule_LoadStringBuffer.unwrap()(rdb, &mut len);
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let text = std::slice::from_raw_parts(p as *const u8, len);
    let res = tape::parse(text, true, LOAD_DEPTH_LIMIT);
    raw::RedisModule_Free.unwrap()(p as *mut c_void);
    match res {
        Ok(t) => emit::emit_root(t) as usize as *mut c_void,
        Err(_) => std::ptr::null_mut(),
    }
}

unsafe extern "C" fn type_aof_rewrite(aof: *mut raw::RedisModuleIO, key: *mut raw::RedisModuleString, value: *mut c_void) {
    let text = doc_text(value as usize as u64);
    raw::RedisModule_EmitAOF.unwrap()(
        aof,
        c"JSON.SET".as_ptr(),
        c"scb".as_ptr(),
        key,
        c".".as_ptr(),
        text.as_ptr() as *const c_char,
        text.len(),
    );
}

fn init(ctx: &Context, _args: &[ValkeyString]) -> Status {
    keys::set_main_thread();
    cmds::register(ctx.ctx)
}

valkey_module! {
    name: "json",
    version: 3,
    allocator: (ValkeyAlloc, ValkeyAlloc),
    data_types: [JSON_TYPE],
    init: init,
    commands: [],
}
