# The id of the node that node $idx has $slot bound to, or "" if none.
proc slot_owner_seen_by {idx slot} {
    foreach range [R $idx CLUSTER SLOTS] {
        if {[lindex $range 0] <= $slot && $slot <= [lindex $range 1]} {
            return [lindex $range 2 2]
        }
    }
    return ""
}

# Drop node $idx's cluster bus links with $node_id and what is queued on them,
# and wait for both to be back. The peer's link is listed once a packet is
# processed on it, so node $idx has then seen a packet built after the drop.
proc renew_cluster_links_with {idx node_id} {
    assert_equal OK [R $idx DEBUG CLUSTERLINK KILL ALL $node_id]
    wait_for_condition 1000 50 {
        [llength [R $idx CLUSTER LINKS]] == ([llength $::servers] - 1) * 2
    } else {
        fail "Node $idx has [llength [R $idx CLUSTER LINKS]] cluster links after dropping those with $node_id"
    }
}

start_cluster 2 2 {tags {external:skip cluster}} {

    test "Verify that slot ownership transfer through gossip propagates deletes to replicas" {
        assert {[s -2 role] eq {slave}}
        wait_for_condition 1000 50 {
            [s -2 master_link_status] eq {up}
        } else {
            fail "Instance #2 master link status is not up"
        }

        assert {[s -3 role] eq {slave}}
        wait_for_condition 1000 50 {
            [s -3 master_link_status] eq {up}
        } else {
            fail "Instance #3 master link status is not up"
        }

        # Set a single key that will be used to test deletion
        set key "FOO"
        R 0 SET $key TEST
        set key_slot [R 0 cluster keyslot $key]
        set slot_keys_num [R 0 cluster countkeysinslot $key_slot]
        assert {$slot_keys_num > 0}

        # Wait for replica to have the key
        R 2 readonly
        wait_for_condition 1000 50 {
            [R 2 exists $key] eq "1"
        } else {
            fail "Test key was not replicated"
        }

        assert_equal [R 2 cluster countkeysinslot $key_slot] $slot_keys_num

        # Assert other shards in cluster doesn't have the key
        assert_equal [R 1 cluster countkeysinslot $key_slot] "0"
        assert_equal [R 3 cluster countkeysinslot $key_slot] "0"

        set nodeid [R 1 cluster myid]

        R 1 cluster bumpepoch
        # Move $key_slot to node 1
        assert_equal [R 1 cluster setslot $key_slot node $nodeid] "OK"

        wait_for_cluster_propagation

        # src master will delete keys in the slot
        wait_for_condition 50 100 {
            [R 0 cluster countkeysinslot $key_slot] eq 0
        } else {
            fail "master 'countkeysinslot $key_slot' did not eq 0"
        }

        # src replica will delete keys in the slot
        wait_for_condition 50 100 {
            [R 2 cluster countkeysinslot $key_slot] eq 0
        } else {
            fail "replica 'countkeysinslot $key_slot' did not eq 0"
        }
    }
}

# The tests below write to primary 0 right after start_cluster returns. A stall
# longer than cluster-node-timeout there would let the other nodes fail it over,
# and the write would get MOVED. Use a longer timeout so that stall cannot fail
# the primary over, while the shutdown and dirty-slot race is still exercised.
# The shutdown test relies on an automatic failover at the end, so the longer
# timeout also delays that promotion (about 4.6 s -> 10.8 s). That is expected:
# do not lower the timeout to speed the test up, or the flake comes back.
start_cluster 3 1 {tags {external:skip cluster} overrides {shutdown-timeout 100 cluster-node-timeout 10000}} {
    test "Primary lost a slot during the shutdown waiting" {
        R 0 set FOO 0

        # Pause the replica.
        pause_process [srv -3 pid]

        # Incr the key and immediately shutdown the primary.
        # The primary waits for the replica to replicate before exiting.
        R 0 incr FOO
        exec kill -SIGTERM [srv 0 pid]
        wait_for_condition 50 100 {
            [s 0 shutdown_in_milliseconds] > 0
        } else {
            fail "Primary not indicating ongoing shutdown."
        }

        # Move the slot to other primary
        R 1 cluster bumpepoch
        R 1 cluster setslot [R 1 cluster keyslot FOO] node [R 1 cluster myid]

        # Waiting for dirty slot update.
        wait_for_log_messages 0 {"*Deleting keys in dirty slot*"} 0 1000 10

        # Resume the replica and make sure primary exits normally instead of crashing.
        resume_process [srv -3 pid]
        wait_for_log_messages 0 {"*Valkey is now ready to exit, bye bye*"} 0 1000 10

        # Make sure that the replica will become the new primary and does not own the key.
        # With cluster-node-timeout 10000 a failed election is retried only after 40 s,
        # so leave room for one retry.
        wait_for_condition 2000 50 {
            [s -3 role] eq {master}
        } else {
            fail "The replica was not converted into primary"
        }
        assert_error {ERR no such key} {R 3 debug object FOO}
    }
}

start_cluster 3 1 {tags {external:skip cluster} overrides {cluster-node-timeout 10000}} {
    test "Primary lost a slot during the manual failover pausing" {
        R 0 set FOO 0

        # Set primaries to drop the FAILOVER_AUTH_REQUEST packets, so that
        # primary 0 will pause until the failover times out.
        R 1 debug drop-cluster-packet-filter 5
        R 2 debug drop-cluster-packet-filter 5

        # Replica doing the manual failover.
        R 3 cluster failover

        # Move the slot to other primary
        R 1 cluster bumpepoch
        R 1 cluster setslot [R 1 cluster keyslot FOO] node [R 1 cluster myid]

        # Waiting for dirty slot update.
        wait_for_log_messages 0 {"*Deleting keys in dirty slot*"} 0 1000 10

        # Make sure primary doesn't crash when deleting the keys.
        R 0 ping

        R 1 debug drop-cluster-packet-filter -1
        R 2 debug drop-cluster-packet-filter -1
    }
}

start_cluster 3 1 {tags {external:skip cluster} overrides {cluster-node-timeout 10000}} {
    test "Primary lost a slot during the client pause command" {
        R 0 set FOO 0

        R 0 client pause 1000000000 write

        # Move the slot to other primary
        R 1 cluster bumpepoch
        R 1 cluster setslot [R 1 cluster keyslot FOO] node [R 1 cluster myid]

        # Waiting for dirty slot update.
        wait_for_log_messages 0 {"*Deleting keys in dirty slot*"} 0 1000 10

        # Make sure primary doesn't crash when deleting the keys.
        R 0 ping

        R 0 client unpause
    }
}

start_cluster 3 0 {tags {external:skip cluster}} {
    test "A slot that its owner claims again is not open to a claim with a lower epoch" {
        set node1_id [R 1 CLUSTER MYID]
        set node2_id [R 2 CLUSTER MYID]

        # Node 2 owns slot 16383 with the highest epoch, and node 0 owns slot 0
        # with the lowest.
        assert_morethan [CI 2 cluster_my_epoch] [CI 1 cluster_my_epoch]
        assert_morethan [CI 1 cluster_my_epoch] [CI 0 cluster_my_epoch]

        # Node 2 stops claiming the slot. Node 0 processes a packet without the
        # slot: it keeps the slot bound to node 2 and holds it as no longer
        # claimed by its owner, which no command shows.
        assert_equal OK [R 2 CLUSTER DELSLOTS 16383]
        renew_cluster_links_with 0 $node2_id
        assert_equal $node2_id [slot_owner_seen_by 0 16383]

        # Node 2 claims the slot again, and node 0 processes a packet with it.
        assert_equal OK [R 2 CLUSTER ADDSLOTS 16383]
        renew_cluster_links_with 0 $node2_id

        # Node 2 goes silent and what it already sent is dropped, so that only
        # what node 0 holds about the slot decides the claim below.
        pause_process [srv -2 pid]
        assert_equal OK [R 0 DEBUG CLUSTERLINK KILL ALL $node2_id]
        assert_equal OK [R 1 DEBUG CLUSTERLINK KILL ALL $node2_id]

        # Node 1 claims slot 16383 with a lower epoch than node 2, and slot 0
        # with a higher epoch than node 0. Node 0 hands over its own slot, so it
        # has processed the claim, and it must have kept slot 16383 on node 2.
        assert_equal OK [R 1 CLUSTER SETSLOT 16383 NODE $node1_id]
        assert_equal OK [R 1 CLUSTER SETSLOT 0 NODE $node1_id]
        wait_for_condition 1000 50 {
            [slot_owner_seen_by 0 0] eq $node1_id
        } else {
            fail "Node 0 has slot 0 bound to [slot_owner_seen_by 0 0], not to node 1 ($node1_id)"
        }
        assert_equal $node2_id [slot_owner_seen_by 0 16383]
    }
}
