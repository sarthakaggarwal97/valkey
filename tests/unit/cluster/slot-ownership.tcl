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
    test "Slot claimed again by its owner is not taken by a node with a lower config epoch" {
        set node0_id [R 0 cluster myid]
        set node1_id [R 1 cluster myid]
        set slot 0
        set node0_slots [dict get [cluster_get_node_by_id 2 $node0_id] slots]

        # Node 0 stops claiming the slot. Node 2 keeps the slot bound to node 0
        # and marks it as not claimed by its owner. No command shows the mark,
        # so wait for node 2 to log the packet that sets it.
        set loglines [count_log_lines -2]
        assert_equal [R 0 cluster delslots $slot] "OK"
        wait_for_log_messages -2 [list "*Mismatch in topology information for sender node $node0_id*"] $loglines 100 100

        # Node 0 claims the slot again. Node 2 drops its links with node 0, so
        # every packet it reads from node 0 after that carries the claim, and
        # the new config epoch of node 0 shows that it has read one.
        assert_equal [R 0 cluster addslots $slot] "OK"
        assert_equal [R 2 debug clusterlink kill all $node0_id] "OK"
        assert_match "*BUMPED*" [R 0 cluster bumpepoch]
        wait_for_condition 100 100 {
            [dict get [cluster_get_node_by_id 2 $node0_id] config_epoch] eq [CI 0 cluster_my_epoch]
        } else {
            fail "Node 2 has config epoch [dict get [cluster_get_node_by_id 2 $node0_id] config_epoch] for node 0, node 0 has [CI 0 cluster_my_epoch]"
        }
        assert_morethan [CI 0 cluster_my_epoch] [CI 1 cluster_my_epoch]

        # Node 1 claims the slot with its lower config epoch. Node 0 is paused,
        # so it cannot take the slot back on node 2. Node 2 changes nothing a
        # command shows when it rejects the claim, so wait for it to log it.
        pause_process [srv 0 pid]
        set loglines [count_log_lines -2]
        assert_equal [R 1 cluster setslot $slot node $node1_id] "OK"
        wait_for_log_messages -2 [list "*Mismatch in topology information for sender node $node1_id*"] $loglines 100 100
        assert_equal $node0_slots [dict get [cluster_get_node_by_id 2 $node0_id] slots]

        # Node 1 gives up the slot once node 0 claims it again.
        resume_process [srv 0 pid]
        wait_for_cluster_propagation
    }
}
