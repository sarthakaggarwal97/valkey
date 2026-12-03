#!/bin/sh
# Built-in C, the same C as a module on the reference server, and the tuned Rust module on the same reference server.
cd /dev/shm/jw/rp2
REF=/dev/shm/jw/ref/src/valkey-server
FAST=/dev/shm/jw/fd-fast/src/valkey-server
CSO=/dev/shm/jw/rp2/libjson-fd.so
RS=/dev/shm/jw/rs/libvalkey_json_rs_v3_final.so
for r in 1 2; do
  for op in incr-score incr-ints get-order set-age get-records set-emb-short get-emb-short incr-age get-profile set-profile; do
    python3 profcmp.py --server $FAST --op $op --tag builtin --out res/r$r > /dev/null 2>res/r$r.$op.builtin.err
    python3 profcmp.py --server $REF --module $CSO --op $op --tag cso --out res/r$r > /dev/null 2>res/r$r.$op.cso.err
    python3 profcmp.py --server $REF --module $RS --op $op --tag rust --out res/r$r > /dev/null 2>res/r$r.$op.rust.err
    echo "r$r $op" >> res/status
  done
done
echo done >> res/status
