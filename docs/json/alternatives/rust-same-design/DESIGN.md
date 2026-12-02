# Rust JSON module v3: design and mapping to the C built-in

v3 ports the storage design of the C built-in JSON engine
(`valkey-json-builtin/src/modules/json/`: `json_engine.c`, `json_engine_format.h`,
`json_path.c`, `json_cmd.c`, `json_module.c`) to Rust, so a C-vs-Rust comparison
measures the language and not the design. The C tree was only read.
The byte formats are the C formats.

## Layout

| file | what it holds | C counterpart |
|---|---|---|
| `src/format.rs` | packed tags, spine word tags, node layouts, varints, pointer readers | `json_engine_format.h` |
| `src/num.rs` | number lexing and classification, shortest round-trip printing (`ryu`, `itoa`) | `classifyNumber`, `json_num.c` |
| `src/keys.rs` | shared key table: member name -> u32 id, reference counted, segmented slots | engine section 2 |
| `src/tape.rs` | tape (flat pre-order entries + string arena), tokeniser, container close (decides packed / typed / spine) | sections 3, 4 |
| `src/emit.rs` | emitter: tape -> packed nodes, typed array nodes, spine ARRAY/OBJECT nodes | section 5 |
| `src/read.rs` | `Ref` (reads a document in place), iteration, lookup, serialiser, equality, free, O(1) totals | sections 6, 8, 9, 10 |
| `src/edit.rs` | mutation: node-level changes, packed-node splice / in-place, tape re-emit | section 11 |
| `src/path.rs` | JSONPath compiler, LRU path cache, evaluator | `json_path.c` |
| `src/cmds.rs` | the 18 commands, replies written straight to the module API | `json_cmd.c` |
| `src/lib.rs` | native type `RustJSON3` and its callbacks, module entry | `json_module.c` |
| `src/alloc.rs` | node allocation through the server allocator, per-thread byte/node accumulator | `nodeAlloc`, `nodeAcct` |

## The nine properties, and where each lives

1. **Packed binary node format.** A document is a tree in which every subtree
   that fits the caps (4096 bytes, 128 entries, the C defaults) is one `PACKED`
   node: one heap block holding a tag-prefixed byte string with no pointers
   (`format.rs`, tags `PK_*`; sizes in 1 or 2 bytes so a value can be stepped
   over). What does not fit becomes spine nodes: `ARRAY` (32-byte header + one
   64-bit word per element) and `OBJECT` (header + (key word, value word)
   entries in insertion order + an open-addressing index of 1/2/4-byte cells).
   A word is a 3-bit tagged `u64`: pointer to a node, inline int (61 bit),
   inline double (rotated bits), inline decimal, inline string up to 7 bytes,
   null/false/true/+0/-0, or a key id. Larger scalars are `STR` / `BOXNUM`
   nodes. The task text says "offsets, not pointers"; the C engine uses
   pointers inside words (heap nodes are 8-aligned, the low 3 bits are the
   tag), and v3 does the same.
2. **Shared interned key table.** `keys.rs`. Each member name is stored once per
   module with a reference count; objects hold 32-bit ids (varints in packed
   nodes, `W_KEYID` words in spine nodes). The slot also keeps the pre-escaped
   `"name":` bytes, so the serialiser copies them. Segments double and never
   move, so a lazy-free or save thread can read a name while the main thread
   interns another. A count that reaches zero on the main thread frees the slot;
   off the main thread it sets a dirty flag and the next intern miss sweeps.
3. **Typed homogeneous arrays.** `Tape::close` picks a typed array for all-int
   (i8/i16/i32/i64 by range), all-double, all-decimal-of-one-scale arrays. They
   are `PK_TARR*` inside a packed node, or a `TARRAY` heap node when over the
   caps. Over the caps, arrays of strings of up to 15 bytes (`EK_STR`, 16
   bytes each) and of only null/true/false (`EK_LIT`, 1 byte each) are also
   plain packed arrays. Edits keep the kind when the new value fits and
   convert to a generic `ARRAY` otherwise.
4. **Numbers in binary, shortest round trip.** Integers are i64; decimals
   (plain notation, up to 18 digits, scale up to 31) are stored as scaled
   integer + scale and print back exactly; other doubles are f64 printed with
   `ryu` digits in ECMAScript layout plus `.0`; anything else (1e5, 1E+2, 20
   digit integers) keeps its source text (`RAW`). This is the classification
   of `classifyNumber`, and it is why `1.50` and `1e5` survive a round trip as
   the C engine returns them. A pure "binary f64 for every non-integer" would
   change replies (`1.50` would print `1.5`), which the smoke test forbids.
5. **One-pass parser.** `tape::parse` is a hand-written tokeniser (8-byte SWAR
   scan for string bytes, UTF-8 validation on untrusted input) that writes a
   flat tape directly; `close()` computes the packed size, typed kind and fit of
   each container as it is closed. The emitter then writes each node once with
   an exact-size allocation. There is no tree. (The tape is the intermediate
   form of the C engine too.)
6. **Compiled path cache.** `path::get_path`: LRU of 256 compiled paths of up to
   128 bytes, keyed by the path text; a compiled path holds a reference on the
   key ids of its names, so evaluation does not hash names. The evaluator
   walks packed bytes and spine nodes in place and yields `Ref`s (a pointer or
   a word); a locator is recorded only for write commands. Replies are
   serialised into one reusable buffer and handed to the server once.
7. **O(1) memory accounting.** The root spine node stores the number of nodes
   and bytes (usable sizes) of the whole document. Every node allocation and
   free adds to a per-thread accumulator; `mutate` resets it, runs the change,
   and adds the delta to the root. `mem_usage`, `JSON.DEBUG MEMORY key` and
   `free_effort` read the cached values (a non-spine root is one node, so its
   usable size is the answer). `tests/engine.rs` re-walks the document after
   every random mutation and requires the cached numbers to equal the walk.
8. **Background free.** The type registers `free_effort` (node count for a
   spine root, 1 otherwise). The server unlinks a value above its
   `lazyfree-threshold` on a bio thread; the free path takes no engine state
   except the key table (atomic decrements). Checked with `UNLINK` and
   `FLUSHALL ASYNC` (`lazyfreed_objects` rises, later inserts reuse the ids).
9. **In-place mutation.** `edit::mutate` follows the locator slot by slot. A
   spine slot is overwritten (the value is emitted straight into it). Inside a
   packed node: (a) a scalar of the same encoded size is overwritten in place
   (NUMINCRBY on an int, SET of the same type and length); (b) otherwise the
   byte range is spliced (realloc, memmove the tail, patch the enclosing size
   and count fields), which covers STRAPPEND, DEL, ARRPOP, ARRAPPEND and SET of
   a different size; (c) only when a size field would overflow or the node
   would pass the caps is that one node re-emitted through a tape (and it may
   then become spine). Typed-array elements are overwritten in place when the
   new number has the element's kind and fits its width. The whole document is
   never serialised for a change.

## Module surface

Native type `RustJSON3` with `rdb_save` / `rdb_load` (the document as JSON text,
as the C module does), `free`, `mem_usage` (O(1)), `copy`, `free_effort`, and
`aof_rewrite` (`JSON.SET key . text`). Commands (same syntax and replies as the
C built-in): `JSON.SET` (NX/XX), `GET` (several paths, INDENT/NEWLINE/SPACE,
legacy and `$`), `MGET`, `DEL`, `TYPE`, `NUMINCRBY`, `NUMMULTBY`, `STRAPPEND`,
`STRLEN`, `ARRAPPEND`, `ARRLEN`, `ARRPOP`, `ARRINDEX`, `OBJLEN`, `OBJKEYS`,
`TOGGLE`, `CLEAR`, `DEBUG MEMORY`. Write commands replicate verbatim and publish
`json.<cmd>` keyspace events like the C module.

Paths: `$`, `.key`, `['key']`, `["key"]`, `[n]`, `[-n]`, `[*]`, `.*`, `..key`,
`..[*]`, `..[n]` and the legacy forms (`.a.b[0]`, `a.b`, `.`).

## What was left out, and why

| left out | reason |
|---|---|
| Path slices, unions, filters (`[1:3]`, `['a','b']`, `[?(@.x>1)]`) | outside the contract and not used by `bench_v2`; a path using them is a syntax error. |
| Document-dependent error timing of malformed paths | C compiles lazily while evaluating; v3 reports a malformed path before touching the document. Same text, possibly different moment. |
| `JSON.ARRINSERT/ARRTRIM/MSET/MERGE/RESP/FORGET`, `DEBUG FIELDS/DEPTH/MAX-*` | not in the command list of the task. (`mutate` already has the ops they need.) |
| `json.*` config (`max-document-size`, `max-path-limit`, `max-packed-bytes`, `max-packed-entries`) | fixed at the C defaults (0 = no size limit, 128, 4096, 128). `tape::set_caps` exists but nothing exposes it and no test sets other caps. |
| SipHash with a per-process seed for the key table | v3 uses a plain multiplicative fold hash (no hash-flooding protection). Upgrade if untrusted clients choose member names. |
| Active defrag (`jsonDocDefrag`), digest (`DEBUG DIGEST-VALUE`), INFO statistics | not part of the nine properties. |
| Non-recursive walks | `copy_ref`, `copy_edit`, `word_free`, the serialiser and the path walker recurse on document depth. Depth is bounded (128 for clients, 1024 for RDB/replication), so the stack stays small. `shortcut:` raise the load limit only together with explicit stack walks. |
| Raw numbers >= 1e309 range checks on untrusted input | kept (error `NumRange` maps to the parse error); no other number limits. |

## Tuning added after the first measurements

The first version was 1.1 to 3.7 times slower than the C built-in. Profiling traced the
larger gaps to tuning the C code had and this module lacked. Each item below was added,
measured and checked against the C built-in (`measurements/`).

| added | where |
|---|---|
| Path cache that is direct-mapped: a miss replaces one slot and searches nothing | `path.rs`, `get_path` |
| Splice of any value that fits a packed node, of array inserts and of new object members (before: scalars only, everything else re-emitted the node) | `edit.rs`, `splice_plan`, `encode_value` |
| Tape pooling: the buffers of a finished tape are reused | `tape.rs`, `POOL` |
| Inline small vectors for the lists a write builds (match order, locator steps, encoded bytes, splice ancestors) | `small.rs` |
| Predicted-key cache while parsing, as in the C parser | `tape.rs`, `key_text` |
| Integers and decimals printed straight into the output, eight digits at a time | `num.rs`, `put_digits` |
| Short keys and strings copied inline in the serialiser, and string and boxed-number nodes written without decoding | `read.rs`, `format.rs` `copy_short` |
| One pass over a string while lexing (end of string and non-ASCII check together) | `tape.rs`, `scan_plain` |
| Integer lexing without overflow checks for the first 18 digits, and the fraction folded into the mantissa | `num.rs`, `lex_number` |

## Verification

* `cargo test --release --features system-alloc`: round trip of all 18 data
  files (tape equality + fixed point), cached totals equal a full walk, key
  table (shared, freed at zero, ids reused, nothing leaked after all documents
  are freed), typed array kinds, path compiler and evaluator, and about 660 random
  mutations (replace, append, insert, trim, object add, remove, strappend) applied
  once through the node-level fast paths and once through the whole-document
  re-emit reference, compared after each step.
* `tools/fuzz.py`: thousands of random commands against the C built-in on
  the real files; replies and the final `JSON.GET $` equal, also after
  `DEBUG RELOAD`. `tools/diff_probe.py`: 370 hand-written read and write cases
  (legacy and `$` paths, errors, NX/XX, multi-path, INDENT) equal to C, except
  `JSON.DEBUG MEMORY` with a path (a different size model).
* `smoke.sh` (acceptance): builds, runs the cargo tests, then `smoke.py`.
