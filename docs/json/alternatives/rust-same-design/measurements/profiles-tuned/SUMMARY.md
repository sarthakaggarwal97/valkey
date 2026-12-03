# Profiles of the tuned Rust module

Output of `python3 profsum.py . -v`. Sides: `builtin` is Built-in JSON compiled into the server, `cso` is the same C loaded as a module on the reference server, `rust` is the tuned Rust module on the same reference server, `rustv82` is the same Rust source built with `RUSTFLAGS="-C target-feature=+v8.2a,+lse"`. Two rounds; each figure is their mean.

```
Time per call (us, commandstats, mean of rounds and windows), and counters per call over the whole server process
| Operation | built-in | C as module | Rust | Rust / C module | instr C | instr Rust | instr ratio | cycles C | cycles Rust | IPC C | IPC Rust |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| incr-score | 0.64 | 0.67 | 0.97 | 1.45 | 8693 | 10769 | 1.24 | 2993 | 3763 | 2.90 | 2.86 |
| incr-ints | 0.51 | 0.52 | 0.71 | 1.36 | 7993 | 9063 | 1.13 | 2587 | 3062 | 3.09 | 2.96 |
| get-order | 0.84 | 0.85 | 1.17 | 1.38 | 10337 | 12824 | 1.24 | 3062 | 3928 | 3.38 | 3.26 |
| set-age | 0.46 | 0.48 | 0.64 | 1.33 | 7479 | 8490 | 1.14 | 2506 | 2899 | 2.98 | 2.93 |
| get-records | 11543.41 | 11564.50 | 15432.92 | 1.33 | 84697401 | 118846396 | 1.40 | 19583444 | 29176957 | 4.32 | 4.07 |
| set-emb-short | 47.47 | 47.33 | 64.23 | 1.36 | 527109 | 583693 | 1.11 | 119488 | 160191 | 4.41 | 3.64 |
| get-emb-short | 13.46 | 13.50 | 18.51 | 1.37 | 117846 | 170844 | 1.45 | 33955 | 46061 | 3.47 | 3.71 |
| incr-age | 0.51 | 0.51 | 0.65 | 1.26 | 7688 | 8304 | 1.08 | 2562 | 2905 | 3.00 | 2.86 |
| get-profile | 0.66 | 0.67 | 0.84 | 1.25 | 8434 | 9485 | 1.12 | 2679 | 3063 | 3.15 | 3.10 |
| set-profile | 2.37 | 2.38 | 2.64 | 1.11 | 25167 | 26606 | 1.06 | 7412 | 8064 | 3.40 | 3.30 |

Cycles per call by library (whole-process cycles x sample share)
| Operation | server C | server Rust | JSON code C | JSON code Rust | JSON ratio | libc C | libc Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| incr-score | 2012 | 2289 | 837 | 1277 | 1.53 | 141 | 190 |
| incr-ints | 1852 | 2002 | 592 | 938 | 1.58 | 139 | 111 |
| get-order | 1579 | 2047 | 1361 | 1674 | 1.23 | 120 | 198 |
| set-age | 1970 | 2038 | 407 | 732 | 1.80 | 126 | 123 |
| get-records | 200730 | 91907 | 17817996 | 27381115 | 1.54 | 642337 | 669611 |
| set-emb-short | 4116 | 4157 | 114165 | 154768 | 1.36 | 1099 | 1161 |
| get-emb-short | 2553 | 2275 | 30539 | 42947 | 1.41 | 818 | 778 |
| incr-age | 1959 | 1949 | 475 | 839 | 1.77 | 124 | 110 |
| get-profile | 1600 | 1538 | 938 | 1397 | 1.49 | 137 | 123 |
| set-profile | 3042 | 3087 | 4161 | 4650 | 1.12 | 195 | 305 |

Other counters per call: branch mispredicts, L1D refills, L1I refills, frontend stall cycles, backend stall cycles
| Operation | brmiss C | brmiss Rust | L1D C | L1D Rust | L1I C | L1I Rust | FE stall C | FE stall Rust | BE stall C | BE stall Rust |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| incr-score | 8 | 9 | 15 | 14 | 64 | 124 | 538 | 648 | 364 | 416 |
| incr-ints | 5 | 3 | 20 | 17 | 54 | 88 | 480 | 544 | 259 | 323 |
| get-order | 14 | 14 | 31 | 31 | 16 | 40 | 379 | 457 | 522 | 798 |
| set-age | 6 | 6 | 14 | 16 | 33 | 67 | 404 | 485 | 351 | 339 |
| get-records | 70292 | 70865 | 249415 | 253001 | 9843 | 10516 | 998329 | 1254774 | 6170132 | 8844133 |
| set-emb-short | 1547 | 1560 | 465 | 456 | 410 | 420 | 9335 | 9596 | 13964 | 46240 |
| get-emb-short | 386 | 728 | 121 | 120 | 122 | 121 | 2845 | 4077 | 9533 | 6802 |
| incr-age | 7 | 7 | 14 | 16 | 30 | 72 | 427 | 541 | 333 | 335 |
| get-profile | 11 | 11 | 30 | 41 | 28 | 35 | 397 | 430 | 391 | 490 |
| set-profile | 22 | 28 | 68 | 60 | 151 | 138 | 922 | 1053 | 1256 | 1459 |

Rust built for armv8.2-a like the C code
| Operation | C module (us) | Rust default (us) | Rust armv8.2-a (us) | default / C | armv8.2-a / C | instr default | instr armv8.2-a |
|---|---:|---:|---:|---:|---:|---:|---:|
| incr-score | 0.67 | 0.97 | 0.96 | 1.45 | 1.44 | 10769 | 10724 |
| incr-ints | 0.52 | 0.71 | 0.72 | 1.36 | 1.37 | 9063 | 9054 |
| get-order | 0.85 | 1.17 | 1.18 | 1.38 | 1.39 | 12824 | 12864 |
| set-age | 0.48 | 0.64 | 0.64 | 1.33 | 1.32 | 8490 | 8520 |
| get-records | 11564.50 | 15432.92 | 15306.37 | 1.33 | 1.32 | 118846396 | 117247209 |
| set-emb-short | 47.33 | 64.23 | 65.06 | 1.36 | 1.37 | 583693 | 585761 |
| get-emb-short | 13.50 | 18.51 | 18.31 | 1.37 | 1.36 | 170844 | 170620 |
| incr-age | 0.51 | 0.65 | 0.64 | 1.26 | 1.25 | 8304 | 8354 |
| get-profile | 0.67 | 0.84 | 0.84 | 1.25 | 1.26 | 9485 | 9498 |
| set-profile | 2.38 | 2.64 | 2.61 | 1.11 | 1.10 | 26606 | 26376 |

Where the extra cycles of the Rust module go: its own code, the allocator (je_* symbols), and everything else
| Operation | extra cycles per call | in the Rust code | in the allocator | elsewhere |
|---|---:|---:|---:|---:|
| incr-score | 770 | 57% | 20% | 23% |
| incr-ints | 475 | 73% | 23% | 4% |
| get-order | 866 | 36% | 17% | 47% |
| set-age | 394 | 83% | -1% | 19% |
| get-records | 9593513 | 100% | 0% | 0% |
| set-emb-short | 40703 | 100% | 0% | 0% |
| get-emb-short | 12105 | 102% | -1% | -1% |
| incr-age | 343 | 106% | -6% | 0% |
| get-profile | 384 | 119% | -5% | -15% |
| set-profile | 652 | 75% | 5% | 20% |

==== incr-score
-- cso (cycles per call by symbol)
      224  valkey-server  je_malloc_usable_size
      123  libjson-fd.so  doubleToDecimal
      109  valkey-server  parseMultibulk
      108  valkey-server  processInputBuffer
      103  libjson-fd.so  jsonDocRoot
       97  valkey-server  call
       97  valkey-server  je_malloc
       95  valkey-server  findBucket.lto_priv.0
       86  valkey-server  je_sdallocx
       73  valkey-server  VM_ModuleTypeGetType
       72  libjson-fd.so  jsonNumCommand.part.0
       70  libjson-fd.so  jsonDoublePrint
       51  valkey-server  processCommand
       47  valkey-server  objectGetVal
       44  valkey-server  lookupKey
       44  libc.so.6      __GI___memcpy_sve
       42  libjson-fd.so  jsonDoubleParse
       40  libjson-fd.so  packedMember.constprop.0
       36  libjson-fd.so  mutSetScalar
       34  valkey-server  _addReplyToBufferOrList
       33  libc.so.6      __memchr_generic
       32  valkey-server  addKeysToIncrFindBatch
-- rust (cycles per call by symbol)
      301  valkey-server  je_malloc_usable_size
      212  libvalkey_json ryu::pretty::format64
      206  valkey-server  parseMultibulk
      170  valkey-server  je_malloc
      118  libvalkey_json valkey_json_rs_v3::cmds::num_apply
      115  libvalkey_json <valkey_json_rs_v3::path::Ev>::apply
      104  valkey-server  je_sdallocx
       97  valkey-server  findBucket.lto_priv.0
       94  valkey-server  processInputBuffer
       89  libvalkey_json valkey_json_rs_v3::num::print_f64
       78  valkey-server  call
       65  libvalkey_json valkey_json_rs_v3::read::object_get
       62  valkey-server  VM_ModuleTypeGetType
       61  libc.so.6      __GI___memcpy_sve
       61  libvalkey_json valkey_json_rs_v3::num::lex_number
       59  libc.so.6      __memchr_generic
       56  valkey-server  createEmbeddedStringObjectWithKeyAndExpire.lto_priv.0
       55  valkey-server  processCommand
       50  libvalkey_json valkey_json_rs_v3::cmds::parse_number_arg
       45  valkey-server  objectGetVal
       39  valkey-server  sdswrite
       37  libvalkey_json ryu::pretty::mantissa::write_mantissa_long
-- rustv82 (cycles per call by symbol)
      295  valkey-server  je_malloc_usable_size
      224  valkey-server  parseMultibulk
      211  libvalkey_json ryu::pretty::format64
      174  valkey-server  je_malloc
      111  libvalkey_json valkey_json_rs_v3::cmds::num_apply
      110  libvalkey_json <valkey_json_rs_v3::path::Ev>::apply
       99  valkey-server  findBucket.lto_priv.0
       98  valkey-server  je_sdallocx
       94  valkey-server  processInputBuffer
       86  libvalkey_json valkey_json_rs_v3::num::print_f64
       83  valkey-server  call
       65  libc.so.6      __memchr_generic
       62  libvalkey_json valkey_json_rs_v3::num::lex_number
       59  valkey-server  createEmbeddedStringObjectWithKeyAndExpire.lto_priv.0
       56  libvalkey_json valkey_json_rs_v3::read::object_get
       56  libc.so.6      __GI___memcpy_sve
       56  valkey-server  VM_ModuleTypeGetType
       52  valkey-server  processCommand
       51  libvalkey_json valkey_json_rs_v3::cmds::parse_number_arg
       41  valkey-server  objectGetVal
       35  libvalkey_json <valkey_json_rs_v3::tape::Tape>::new
       35  libvalkey_json valkey_json_rs_v3::edit::packed_edit

==== incr-ints
-- cso (cycles per call by symbol)
      192  valkey-server  je_malloc_usable_size
      128  libjson-fd.so  jsonPathCompile
      112  valkey-server  parseMultibulk
       97  valkey-server  call
       95  valkey-server  findBucket.lto_priv.0
       85  valkey-server  je_malloc
       81  valkey-server  je_sdallocx
       68  valkey-server  processInputBuffer
       65  libjson-fd.so  jsonRefInt
       56  libjson-fd.so  jsonNumCommand.part.0
       50  libjson-fd.so  jsonPathEval
       48  valkey-server  lookupKey
       47  valkey-server  processCommand
       46  libc.so.6      __GI___memcpy_sve
       44  libc.so.6      __memchr_generic
       43  valkey-server  objectGetVal
       39  libjson-fd.so  compileInto.constprop.0
       37  libjson-fd.so  jsonInt64Print
       35  valkey-server  _addReplyToBufferOrList
       33  valkey-server  ustime
       32  libjson-fd.so  newStep
       29  valkey-server  addKeysToIncrFindBatch
-- rust (cycles per call by symbol)
      247  valkey-server  je_malloc_usable_size
      132  libvalkey_json valkey_json_rs_v3::cmds::num_apply
      117  valkey-server  je_malloc
      109  valkey-server  parseMultibulk
      107  valkey-server  je_sdallocx
       90  valkey-server  call
       88  libvalkey_json valkey_json_rs_v3::path::get_path
       86  valkey-server  findBucket.lto_priv.0
       79  libvalkey_json valkey_json_rs_v3::read::tarray_elem_scalar
       75  valkey-server  processInputBuffer
       55  valkey-server  processCommand
       54  libvalkey_json valkey_json_rs_v3::path::compile
       46  valkey-server  objectGetVal
       44  libvalkey_json <valkey_json_rs_v3::path::Ev>::walk
       43  libvalkey_json <valkey_json_rs_v3::path::Path as core::ops::drop::Drop>::drop
       42  valkey-server  lookupKey
       41  valkey-server  _addReplyToBufferOrList
       41  libvalkey_json valkey_json_rs_v3::num::print_i64
       39  libvalkey_json <valkey_json_rs_v3::tape::Tape>::new
       38  libvalkey_json <valkey_json_rs_v3::cmds::Query as core::ops::drop::Drop>::drop
       36  libvalkey_json valkey_json_rs_v3::cmds::write_query
       34  valkey-server  ustime
-- rustv82 (cycles per call by symbol)
      238  valkey-server  je_malloc_usable_size
      137  libvalkey_json valkey_json_rs_v3::cmds::num_apply
      124  valkey-server  je_malloc
      114  valkey-server  je_sdallocx
      102  valkey-server  parseMultibulk
       93  valkey-server  call
       92  libvalkey_json valkey_json_rs_v3::path::get_path
       89  libvalkey_json valkey_json_rs_v3::read::tarray_elem_scalar
       85  valkey-server  findBucket.lto_priv.0
       71  valkey-server  processInputBuffer
       52  libvalkey_json valkey_json_rs_v3::path::compile
       48  valkey-server  processCommand
       46  valkey-server  objectGetVal
       46  libvalkey_json valkey_json_rs_v3::num::print_i64
       43  valkey-server  lookupKey
       40  libvalkey_json <valkey_json_rs_v3::path::Path as core::ops::drop::Drop>::drop
       39  libvalkey_json <valkey_json_rs_v3::tape::Tape>::new
       38  valkey-server  _addReplyToBufferOrList
       37  libvalkey_json <valkey_json_rs_v3::path::Ev>::walk
       35  valkey-server  ustime
       33  libvalkey_json valkey_json_rs_v3::cmds::write_query
       32  libc.so.6      __memchr_generic

==== get-order
-- cso (cycles per call by symbol)
     1120  libjson-fd.so  serPackedCompact
      135  valkey-server  je_malloc_usable_size
      120  libjson-fd.so  jsonDocRoot
      107  valkey-server  processInputBuffer
       89  valkey-server  findBucket.lto_priv.0
       88  valkey-server  VM_ModuleTypeGetType
       83  valkey-server  call
       72  libc.so.6      __GI___memcpy_sve
       63  valkey-server  je_sdallocx
       62  valkey-server  je_malloc
       52  valkey-server  parseMultibulk
       47  valkey-server  processCommand
       39  valkey-server  _addReplyToBufferOrList
       37  valkey-server  _addReplyPayloadToList.lto_priv.0
       34  valkey-server  ustime
       34  valkey-server  lookupKey
       31  valkey-server  addKeysToIncrFindBatch
       28  valkey-server  commandlogPushEntryIfNeeded.lto_priv.0
       28  libjson-fd.so  jsonGetCommand
       27  valkey-server  siphash
       27  valkey-server  ValkeyModuleCommandDispatcher
       27  valkey-server  lookupCommandLogic
-- rust (cycles per call by symbol)
      940  libvalkey_json valkey_json_rs_v3::read::ser_packed
      263  libvalkey_json valkey_json_rs_v3::num::print_dec
      234  valkey-server  je_malloc_usable_size
      203  valkey-server  parseMultibulk
      146  valkey-server  findBucket.lto_priv.0
      125  valkey-server  je_malloc
      102  libvalkey_json valkey_json_rs_v3::read::write_scalar
      101  valkey-server  processInputBuffer
       96  libvalkey_json valkey_json_rs_v3::cmds::append_get
       92  valkey-server  lookupCommandLogic
       69  libc.so.6      __GI___memcpy_sve
       62  valkey-server  VM_ModuleTypeGetType
       60  valkey-server  call
       54  libc.so.6      __strcasecmp
       53  libvalkey_json valkey_json_rs_v3::cmds::json_get
       50  libvalkey_json valkey_json_rs_v3::num::print_i64
       49  libc.so.6      __memchr_generic
       47  valkey-server  createEmbeddedStringObjectWithKeyAndExpire.lto_priv.0
       46  valkey-server  je_sdallocx
       39  libvalkey_json valkey_json_rs_v3::read::packed_scalar
       39  valkey-server  processCommand
       35  valkey-server  addKeysToIncrFindBatch
-- rustv82 (cycles per call by symbol)
      938  libvalkey_json valkey_json_rs_v3::read::ser_packed
      271  libvalkey_json valkey_json_rs_v3::num::print_dec
      229  valkey-server  je_malloc_usable_size
      189  valkey-server  parseMultibulk
      145  valkey-server  findBucket.lto_priv.0
      129  valkey-server  je_malloc
      109  libvalkey_json valkey_json_rs_v3::cmds::append_get
      102  valkey-server  processInputBuffer
       95  libvalkey_json valkey_json_rs_v3::read::write_scalar
       87  valkey-server  lookupCommandLogic
       70  libc.so.6      __GI___memcpy_sve
       65  valkey-server  VM_ModuleTypeGetType
       61  valkey-server  call
       61  libc.so.6      __strcasecmp
       54  libvalkey_json valkey_json_rs_v3::num::print_i64
       53  valkey-server  createEmbeddedStringObjectWithKeyAndExpire.lto_priv.0
       50  libc.so.6      __memchr_generic
       44  valkey-server  je_sdallocx
       44  libvalkey_json valkey_json_rs_v3::cmds::json_get
       43  valkey-server  processCommand
       40  libvalkey_json valkey_json_rs_v3::read::packed_scalar
       36  valkey-server  siphash_nocase

==== set-age
-- cso (cycles per call by symbol)
      221  valkey-server  je_malloc_usable_size
      154  valkey-server  parseMultibulk
      119  valkey-server  je_malloc
      101  libjson-fd.so  jsonDocMemUsage
       93  valkey-server  processInputBuffer
       88  valkey-server  findBucket.lto_priv.0
       84  valkey-server  call
       75  valkey-server  je_sdallocx
       66  valkey-server  VM_ModuleTypeGetType
       51  valkey-server  processCommand
       42  libc.so.6      __memchr_generic
       40  libjson-fd.so  jsonPathEval
       39  libjson-fd.so  jsonSetCheck
       38  valkey-server  createEmbeddedStringObjectWithKeyAndExpire.lto_priv.0
       36  valkey-server  _addReplyToBufferOrList
       35  valkey-server  lookupKey
       34  libjson-fd.so  mutSetScalar
       33  libjson-fd.so  jsonObjectGetById
       33  libc.so.6      __GI___memcpy_sve
       31  valkey-server  ustime
       30  libjson-fd.so  packedMember.constprop.0
       30  libjson-fd.so  jsonSetCommand
-- rust (cycles per call by symbol)
      208  valkey-server  je_malloc_usable_size
      124  libvalkey_json <valkey_json_rs_v3::path::Ev>::apply
      121  valkey-server  parseMultibulk
      103  valkey-server  processInputBuffer
       96  valkey-server  je_malloc
       94  valkey-server  findBucket.lto_priv.0
       84  valkey-server  call
       79  valkey-server  je_sdallocx
       77  valkey-server  VM_ModuleTypeGetType
       73  libvalkey_json valkey_json_rs_v3::cmds::json_set
       56  libvalkey_json valkey_json_rs_v3::edit::packed_edit
       53  libvalkey_json valkey_json_rs_v3::read::object_get
       52  valkey-server  processCommand
       45  libvalkey_json valkey_json_rs_v3::tape::parse_into
       39  valkey-server  _addReplyToBufferOrList
       38  libc.so.6      __GI___memcpy_sve
       36  libvalkey_json <valkey_json_rs_v3::tape::Tape>::new
       35  valkey-server  ustime
       34  valkey-server  commandlogPushEntryIfNeeded.lto_priv.0
       33  libc.so.6      __memchr_generic
       33  valkey-server  objectGetVal
       32  valkey-server  lookupKey
-- rustv82 (cycles per call by symbol)
      206  valkey-server  je_malloc_usable_size
      127  libvalkey_json <valkey_json_rs_v3::path::Ev>::apply
      126  valkey-server  parseMultibulk
      109  valkey-server  processInputBuffer
       93  valkey-server  je_malloc
       92  valkey-server  findBucket.lto_priv.0
       88  valkey-server  je_sdallocx
       83  valkey-server  call
       76  valkey-server  VM_ModuleTypeGetType
       68  libvalkey_json valkey_json_rs_v3::cmds::json_set
       62  libvalkey_json valkey_json_rs_v3::edit::packed_edit
       54  libvalkey_json valkey_json_rs_v3::read::object_get
       49  valkey-server  processCommand
       43  valkey-server  _addReplyToBufferOrList
       41  libvalkey_json valkey_json_rs_v3::tape::parse_into
       40  libvalkey_json <valkey_json_rs_v3::tape::Tape>::new
       40  libc.so.6      __GI___memcpy_sve
       38  valkey-server  ustime
       35  libc.so.6      __memchr_generic
       34  valkey-server  objectGetVal
       31  valkey-server  lookupKey
       31  libvalkey_json <valkey_json_rs_v3::tape::Tape as core::ops::drop::Drop>::drop

==== get-records
-- cso (cycles per call by symbol)
   16949471  libjson-fd.so  serPackedCompact
   853838  libjson-fd.so  jsonSerialize
   612962  libc.so.6      __GI___memcpy_sve
-- rust (cycles per call by symbol)
   18102843  libvalkey_json valkey_json_rs_v3::read::ser_packed
   3868864  libvalkey_json valkey_json_rs_v3::num::print_dec
   1422377  libvalkey_json valkey_json_rs_v3::read::ser_word
   1299833  libvalkey_json valkey_json_rs_v3::num::print_i64
   1298375  libvalkey_json valkey_json_rs_v3::read::write_scalar
   971593  libvalkey_json valkey_json_rs_v3::format::pk_skip
   655023  libc.so.6      __GI___memcpy_sve
   407019  libvalkey_json valkey_json_rs_v3::read::packed_scalar
-- rustv82 (cycles per call by symbol)
   18425122  libvalkey_json valkey_json_rs_v3::read::ser_packed
   3667470  libvalkey_json valkey_json_rs_v3::num::print_dec
   1389747  libvalkey_json valkey_json_rs_v3::read::ser_word
   1357564  libvalkey_json valkey_json_rs_v3::num::print_i64
   1309288  libvalkey_json valkey_json_rs_v3::read::write_scalar
   801665  libvalkey_json valkey_json_rs_v3::format::pk_skip
   650987  libc.so.6      __GI___memcpy_sve
   479829  libvalkey_json valkey_json_rs_v3::read::packed_scalar

==== set-emb-short
-- cso (cycles per call by symbol)
    64810  libjson-fd.so  tapeNumber
    27399  libjson-fd.so  lexNumberToken
    17332  libjson-fd.so  jsonValParse
     4212  libjson-fd.so  packTypedElements
      920  libc.so.6      __GI___memcpy_sve
-- rust (cycles per call by symbol)
    52503  libvalkey_json valkey_json_rs_v3::num::lex_number
    51309  libvalkey_json valkey_json_rs_v3::tape::parse_into
    29419  libvalkey_json valkey_json_rs_v3::num::classify
    18622  libvalkey_json <valkey_json_rs_v3::tape::Tape>::dec
     2531  libvalkey_json valkey_json_rs_v3::emit::pack_typed_elements
      993  libc.so.6      __GI___memcpy_sve
-- rustv82 (cycles per call by symbol)
    57067  libvalkey_json valkey_json_rs_v3::tape::parse_into
    48510  libvalkey_json valkey_json_rs_v3::num::lex_number
    29708  libvalkey_json valkey_json_rs_v3::num::classify
    19471  libvalkey_json <valkey_json_rs_v3::tape::Tape>::dec
     2504  libvalkey_json valkey_json_rs_v3::emit::pack_typed_elements
      979  libc.so.6      __GI___memcpy_sve

==== get-emb-short
-- cso (cycles per call by symbol)
    30252  libjson-fd.so  outTyped
      710  libc.so.6      __GI___memcpy_sve
      226  valkey-server  je_malloc_usable_size
-- rust (cycles per call by symbol)
    38569  libvalkey_json valkey_json_rs_v3::num::print_dec
     4079  libvalkey_json valkey_json_rs_v3::read::ser_typed_elems
      668  libc.so.6      __GI___memcpy_sve
       94  valkey-server  je_malloc_usable_size
-- rustv82 (cycles per call by symbol)
    38451  libvalkey_json valkey_json_rs_v3::num::print_dec
     3648  libvalkey_json valkey_json_rs_v3::read::ser_typed_elems
      663  libc.so.6      __GI___memcpy_sve

==== incr-age
-- cso (cycles per call by symbol)
      213  valkey-server  je_malloc_usable_size
      114  valkey-server  parseMultibulk
      104  valkey-server  processInputBuffer
       97  valkey-server  findBucket.lto_priv.0
       96  libjson-fd.so  jsonDocRoot
       94  valkey-server  je_malloc
       90  valkey-server  call
       87  valkey-server  je_sdallocx
       66  valkey-server  VM_ModuleTypeGetType
       53  libjson-fd.so  jsonNumCommand.part.0
       49  valkey-server  processCommand
       43  valkey-server  objectGetVal
       43  libc.so.6      __GI___memcpy_sve
       41  valkey-server  lookupKey
       38  libc.so.6      __memchr_generic
       36  valkey-server  ustime
       33  valkey-server  commandlogPushEntryIfNeeded.lto_priv.0
       32  libjson-fd.so  packedMember.constprop.0
       31  libjson-fd.so  jsonPathEval
       31  valkey-server  _addReplyToBufferOrList
       29  valkey-server  commitDeferredReplyBuffer
       28  libjson-fd.so  jsonParseNumberArg
-- rust (cycles per call by symbol)
      192  valkey-server  je_malloc_usable_size
      125  libvalkey_json valkey_json_rs_v3::cmds::num_apply
      120  libvalkey_json <valkey_json_rs_v3::path::Ev>::apply
      116  valkey-server  parseMultibulk
       97  valkey-server  je_malloc
       94  valkey-server  call
       94  valkey-server  findBucket.lto_priv.0
       94  valkey-server  processInputBuffer
       82  valkey-server  je_sdallocx
       59  valkey-server  VM_ModuleTypeGetType
       56  libvalkey_json valkey_json_rs_v3::read::object_get
       49  valkey-server  processCommand
       42  libvalkey_json valkey_json_rs_v3::cmds::write_query
       41  valkey-server  objectGetVal
       41  valkey-server  lookupKey
       36  libvalkey_json valkey_json_rs_v3::num::print_i64
       36  valkey-server  _addReplyToBufferOrList
       36  libc.so.6      __memchr_generic
       34  libvalkey_json valkey_json_rs_v3::edit::packed_edit
       34  valkey-server  ustime
       33  valkey-server  commitDeferredReplyBuffer
       33  valkey-server  commandlogPushEntryIfNeeded.lto_priv.0
-- rustv82 (cycles per call by symbol)
      200  valkey-server  je_malloc_usable_size
      125  libvalkey_json valkey_json_rs_v3::cmds::num_apply
      122  libvalkey_json <valkey_json_rs_v3::path::Ev>::apply
      116  valkey-server  parseMultibulk
      100  valkey-server  processInputBuffer
       98  valkey-server  call
       92  valkey-server  je_malloc
       90  valkey-server  findBucket.lto_priv.0
       80  valkey-server  je_sdallocx
       74  valkey-server  VM_ModuleTypeGetType
       68  libvalkey_json valkey_json_rs_v3::read::object_get
       55  valkey-server  processCommand
       48  valkey-server  objectGetVal
       40  libvalkey_json valkey_json_rs_v3::cmds::write_query
       40  valkey-server  _addReplyToBufferOrList
       39  valkey-server  lookupKey
       36  libvalkey_json valkey_json_rs_v3::num::print_i64
       36  libvalkey_json valkey_json_rs_v3::edit::packed_edit
       36  libc.so.6      __memchr_generic
       35  valkey-server  ustime
       35  libvalkey_json <valkey_json_rs_v3::tape::Tape>::new
       32  libvalkey_json <valkey_json_rs_v3::path::Ev>::walk

==== get-profile
-- cso (cycles per call by symbol)
      692  libjson-fd.so  serPackedCompact
      138  valkey-server  je_malloc_usable_size
      119  libjson-fd.so  jsonDocRoot
      103  valkey-server  processInputBuffer
       89  valkey-server  call
       89  libc.so.6      __GI___memcpy_sve
       86  valkey-server  VM_ModuleTypeGetType
       84  valkey-server  findBucket.lto_priv.0
       68  valkey-server  je_malloc
       66  valkey-server  parseMultibulk
       62  valkey-server  je_sdallocx
       52  valkey-server  processCommand
       37  valkey-server  lookupKey
       35  valkey-server  _addReplyToBufferOrList
       34  valkey-server  ustime
       31  valkey-server  _addReplyPayloadToList.lto_priv.0
       31  valkey-server  commandlogPushEntryIfNeeded.lto_priv.0
       31  libjson-fd.so  jsonGetCommand
       29  valkey-server  siphash
       28  valkey-server  addKeysToIncrFindBatch
       27  valkey-server  ValkeyModuleCommandDispatcher
       26  valkey-server  ull2string
-- rust (cycles per call by symbol)
      808  libvalkey_json valkey_json_rs_v3::read::ser_packed
      155  libvalkey_json valkey_json_rs_v3::num::print_dec
      138  libvalkey_json valkey_json_rs_v3::cmds::append_get
      133  valkey-server  je_malloc_usable_size
      100  valkey-server  processInputBuffer
       97  valkey-server  call
       89  valkey-server  findBucket.lto_priv.0
       78  libc.so.6      __GI___memcpy_sve
       77  valkey-server  VM_ModuleTypeGetType
       62  valkey-server  je_sdallocx
       55  valkey-server  je_malloc
       55  libvalkey_json valkey_json_rs_v3::cmds::json_get
       53  valkey-server  parseMultibulk
       46  libvalkey_json valkey_json_rs_v3::read::write_scalar
       44  valkey-server  processCommand
       36  valkey-server  ustime
       36  valkey-server  _addReplyPayloadToList.lto_priv.0
       35  libvalkey_json <valkey_json_rs_v3::path::Ev>::walk
       34  valkey-server  _addReplyToBufferOrList
       32  libvalkey_json valkey_json_rs_v3::format::pk_skip
       32  valkey-server  lookupKey
       32  valkey-server  commandlogPushEntryIfNeeded.lto_priv.0
-- rustv82 (cycles per call by symbol)
      817  libvalkey_json valkey_json_rs_v3::read::ser_packed
      161  libvalkey_json valkey_json_rs_v3::num::print_dec
      129  libvalkey_json valkey_json_rs_v3::cmds::append_get
      127  valkey-server  je_malloc_usable_size
      104  valkey-server  processInputBuffer
       93  valkey-server  findBucket.lto_priv.0
       88  valkey-server  call
       82  valkey-server  VM_ModuleTypeGetType
       78  libc.so.6      __GI___memcpy_sve
       59  libvalkey_json valkey_json_rs_v3::cmds::json_get
       58  valkey-server  processCommand
       58  valkey-server  parseMultibulk
       53  valkey-server  je_sdallocx
       52  valkey-server  je_malloc
       46  libvalkey_json valkey_json_rs_v3::read::write_scalar
       33  valkey-server  ustime
       31  libvalkey_json <valkey_json_rs_v3::cmds::Query as core::ops::drop::Drop>::drop
       31  valkey-server  _addReplyToBufferOrList
       31  valkey-server  _addReplyPayloadToList.lto_priv.0
       30  valkey-server  lookupKey
       29  libvalkey_json <valkey_json_rs_v3::path::Ev>::walk
       29  valkey-server  ValkeyModuleCommandDispatcher

==== set-profile
-- cso (cycles per call by symbol)
     1402  libjson-fd.so  lexMemberName
      677  libjson-fd.so  lexString
      526  libjson-fd.so  packedReleaseKeys
      438  libjson-fd.so  jsonValParse
      385  libjson-fd.so  packValue
      340  valkey-server  je_malloc_usable_size
      266  libjson-fd.so  tapeClose
      193  valkey-server  findBucket.lto_priv.0
      165  valkey-server  je_malloc
      150  valkey-server  je_sdallocx
      146  valkey-server  parseMultibulk
      127  libjson-fd.so  jsonDocFreeEffort
      116  valkey-server  processInputBuffer
      102  valkey-server  call
       89  libjson-fd.so  tapeNumber
       89  libc.so.6      __GI___memcpy_sve
       86  valkey-server  VM_ModuleTypeGetType
       58  valkey-server  siphash
       54  valkey-server  createUnembeddedObjectWithKeyAndExpire.lto_priv.0
       53  libjson-fd.so  lexNumberToken
       52  valkey-server  objectGetVal
       50  valkey-server  hashtableObjectGetKey
-- rust (cycles per call by symbol)
      853  libvalkey_json valkey_json_rs_v3::tape::lex_string
      852  libvalkey_json <valkey_json_rs_v3::tape::Tape>::key_text
      564  libvalkey_json valkey_json_rs_v3::tape::parse_into
      380  valkey-server  je_malloc_usable_size
      357  libvalkey_json valkey_json_rs_v3::emit::pack_value
      344  libvalkey_json __aarch64_ldadd8_acq_rel
      303  libvalkey_json __aarch64_ldadd8_relax
      271  libvalkey_json <valkey_json_rs_v3::tape::Tape>::close
      214  libvalkey_json valkey_json_rs_v3::read::packed_release_keys
      189  valkey-server  findBucket.lto_priv.0
      156  valkey-server  je_malloc
      150  valkey-server  parseMultibulk
      148  valkey-server  je_sdallocx
      135  libvalkey_json <valkey_json_rs_v3::tape::Tape>::string
      125  libvalkey_json valkey_json_rs_v3::type_free_effort
      116  valkey-server  processInputBuffer
      115  libvalkey_json <valkey_json_rs_v3::tape::Tape>::key
      113  libvalkey_json valkey_json_rs_v3::num::lex_number
      110  libc.so.6      memcmp
      106  libc.so.6      __GI___memcpy_sve
       92  valkey-server  call
       91  valkey-server  VM_ModuleTypeGetType
-- rustv82 (cycles per call by symbol)
     1160  libvalkey_json <valkey_json_rs_v3::tape::Tape>::key_text
      855  libvalkey_json valkey_json_rs_v3::tape::lex_string
      529  libvalkey_json valkey_json_rs_v3::tape::parse_into
      520  libvalkey_json valkey_json_rs_v3::read::packed_release_keys
      368  valkey-server  je_malloc_usable_size
      363  libvalkey_json valkey_json_rs_v3::emit::pack_value
      291  libvalkey_json <valkey_json_rs_v3::tape::Tape>::close
      199  valkey-server  findBucket.lto_priv.0
      167  valkey-server  je_malloc
      161  valkey-server  parseMultibulk
      145  valkey-server  je_sdallocx
      139  valkey-server  processInputBuffer
      134  libvalkey_json <valkey_json_rs_v3::tape::Tape>::string
      130  libvalkey_json valkey_json_rs_v3::type_free_effort
      118  libc.so.6      __GI___memcpy_sve
      108  libvalkey_json <valkey_json_rs_v3::tape::Tape>::key
      100  valkey-server  call
       98  libc.so.6      memcmp
       91  libvalkey_json valkey_json_rs_v3::num::lex_number
       83  libvalkey_json <valkey_json_rs_v3::tape::Tape>::open
       78  valkey-server  VM_ModuleTypeGetType
       62  valkey-server  siphash
```
