start_server {tags {"repl network external:skip cluster:skip"} overrides {save ""}} {
    set primary [srv 0 client]
    start_server {overrides {save "" io-threads 4 io-threads-always-active yes}} {
        set replica [srv 0 client]
        $replica replicaof [srv -1 host] [srv -1 port]
        wait_for_sync $replica

        test {Primary link stays on the main thread with I/O threads enabled} {
            set reads_before [getInfoProperty [$replica info stats] io_threaded_reads_processed]
            set value [string repeat x 32768]
            for {set i 0} {$i < 128} {incr i} {
                $primary set flow-control:$i $value
            }
            set sync_polls 0
            wait_for_condition 50 100 {
                [incr sync_polls] > 0 &&
                [status $primary master_repl_offset] eq [status $replica master_repl_offset]
            } else {
                fail "replica offset didn't match in time"
            }
            assert_equal $value [$replica get flow-control:127]
            set reads_after [getInfoProperty [$replica info stats] io_threaded_reads_processed]

            # Count the replica-side INFO polls and GET, which may be offloaded.
            # The replication stream must not add I/O thread reads.
            assert_lessthan_equal [expr {$reads_after - $reads_before}] [expr {$sync_polls + 3}]

            # Verify that I/O thread reads are active for ordinary clients.
            for {set i 0} {$i < 20} {incr i} {
                assert_equal PONG [$replica ping]
            }
            set client_reads [getInfoProperty [$replica info stats] io_threaded_reads_processed]
            assert_morethan $client_reads $reads_after
        }
    }
}

# A replica that loads the RDB from the socket must find nothing after the RDB
# EOF mark, so the primary holds the replication stream until the first ACK.
# The fake replica speaks plain TCP, so this can't run with TLS.
start_server {tags {"repl external:skip tls:skip"} overrides {save "" repl-diskless-sync yes repl-diskless-sync-delay 0 io-threads 1}} {
    test {No replication stream before the first ACK of a diskless replica with IO threads} {
        # The handshake runs without I/O threads: a reply written by an I/O
        # thread can still count as pending output when PSYNC arrives.
        set replica [socket [srv 0 host] [srv 0 port]]
        fconfigure $replica -translation binary
        puts -nonewline $replica "CLIENT ID\r\n"
        flush $replica
        set cid [string trim [string range [gets $replica] 1 end]]
        puts -nonewline $replica "REPLCONF capa eof capa psync2\r\n"
        flush $replica
        assert_equal {+OK} [string trim [gets $replica]]
        puts -nonewline $replica "PSYNC ? -1\r\n"
        flush $replica
        assert_match {+FULLRESYNC *} [gets $replica]
        set framing [string trim [gets $replica]]
        assert_match {$EOF:*} $framing
        set eofmark [string range $framing 5 end]

        # The whole RDB is sent and the replica is online, but it has not ACKed.
        wait_for_condition 100 100 {
            [string match "*slave0:*,state=online*" [r info replication]]
        } else {
            fail "Replica did not come online: [r info replication]"
        }

        # The SET is now pending output for the replica.
        r set foo bar
        set net_in [get_field_in_client_list $cid [r client list id $cid] tot-net-in]

        # I/O threads are enabled last: the primary is then idle, and the
        # newline below is the event that wakes them up.
        r config set io-threads 4
        r config set io-threads-always-active yes

        # A loading replica keeps the link alive with newlines. Reading one
        # must not make the primary send the pending SET.
        puts -nonewline $replica "\n"
        flush $replica
        wait_for_condition 50 100 {
            [get_field_in_client_list $cid [r client list id $cid] tot-net-in] == $net_in + 1
        } else {
            fail "Primary did not read the newline: [r client list id $cid]"
        }

        # Close the link and read all the primary sent on it: the RDB and its
        # EOF mark, with nothing after it.
        assert_equal 1 [r client kill id $cid]
        set payload [read $replica]
        close $replica
        set mark_pos [string first $eofmark $payload]
        assert_morethan_equal $mark_pos 0
        assert_equal {} [string range $payload [expr {$mark_pos + [string length $eofmark]}] end]
    }
}
