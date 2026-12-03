#!/bin/sh
# The tuned Rust module built for armv8.2-a, as the C code is, on the same reference server.
cd /dev/shm/jw/rp2
REF=/dev/shm/jw/ref/src/valkey-server
RS=/dev/shm/jw/rs/libvalkey_json_rs_v3_v82.so
for r in 1 2; do
  for op in incr-score incr-ints get-order set-age get-records set-emb-short get-emb-short incr-age get-profile set-profile; do
    python3 profcmp.py --server $REF --module $RS --op $op --tag rustv82 --out res/r$r > /dev/null 2>res/r$r.$op.rustv82.err
    echo "v82 r$r $op" >> res/status2
  done
done
echo done >> res/status2
