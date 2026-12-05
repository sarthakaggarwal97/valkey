# Check the basic monitoring and failover capabilities.

tags {tls:skip external:skip cluster singledb} {

set base_conf [list cluster-enabled yes]
start_multiple_servers 5 [list overrides $base_conf] {

test "Cluster nodes are reachable" {
    for {set id 0} {$id < [llength $::servers]} {incr id} {
        # Every node should be reachable.
        wait_for_condition 1000 50 {
            ([catch {R $id ping} ping_reply] == 0) &&
            ($ping_reply eq {PONG})
        } else {
            catch {R $id ping} err
            fail "Node #$id keeps replying '$err' to PING."
        }
    }
}

test "Cluster Join and auto-discovery test" {
    # Use multiple attempts since sometimes nodes timeout
    # while attempting to connect.
    for {set attempts 3} {$attempts > 0} {incr attempts -1} {
        if {[join_nodes_in_cluster] == 1} {
            break
        }
    }
    if {$attempts == 0} {
        fail "Cluster failed to form full mesh"
    }
}

test "Before slots allocation, all nodes report cluster failure" {
    wait_for_cluster_state fail
}

test "Different nodes have different IDs" {
    set ids {}
    set numnodes 0
    for {set id 0} {$id < [llength $::servers]} {incr id} {
        incr numnodes
        # Every node should just know itself.
        set nodeid [dict get [cluster_get_myself $id] id]
        assert {$nodeid ne {}}
        lappend ids $nodeid
    }
    set numids [llength [lsort -unique $ids]]
    assert {$numids == $numnodes}
}

test "It is possible to perform slot allocation" {
    cluster_allocate_slots 5 0
}

test "After the join, every node gets a different config epoch" {
    set trynum 60
    while {[incr trynum -1] != 0} {
        # We check that this condition is true for *all* the nodes.
        set ok 1 ; # Will be set to 0 every time a node is not ok.
        for {set id 0} {$id < [llength $::servers]} {incr id} {
            set epochs {}
            foreach n [get_cluster_nodes $id] {
                lappend epochs [dict get $n config_epoch]
            }
            if {[lsort $epochs] != [lsort -unique $epochs]} {
                set ok 0 ; # At least one collision!
            }
        }
        if {$ok} break
        after 1000
        puts -nonewline .
        flush stdout
    }
    if {$trynum == 0} {
        fail "Config epoch conflict resolution is not working."
    }
}

test "Nodes should report cluster_state is ok now" {
    wait_for_cluster_state ok
}

test "Sanity for CLUSTER COUNTKEYSINSLOT" {
    set reply [R 0 CLUSTER COUNTKEYSINSLOT 0]
    assert {$reply eq 0}
}

test "It is possible to write and read from the cluster" {
    cluster_write_test [srv 0 port]
}

test "CLUSTER RESET SOFT test" {
    set last_epoch_node0 [CI 0 cluster_current_epoch]
    R 0 FLUSHALL
    R 0 CLUSTER RESET
    assert {[CI 0 cluster_current_epoch] eq $last_epoch_node0}

    set last_epoch_node1 [CI 1 cluster_current_epoch]
    R 1 FLUSHALL
    R 1 CLUSTER RESET SOFT
    assert {[CI 1 cluster_current_epoch] eq $last_epoch_node1}
}

test "Coverage: CLUSTER HELP" {
    assert_match "*CLUSTER <subcommand> *" [R 0 CLUSTER HELP]
}

test "Coverage: ASKING" {
    assert_equal {OK} [R 0 ASKING]
}

test "CLUSTER SLAVES and CLUSTER REPLICAS with zero replicas" {
    assert_equal {} [R 0 cluster slaves [R 0 CLUSTER MYID]]
    assert_equal {} [R 0 cluster replicas [R 0 CLUSTER MYID]]
}

} ;# stop servers

} ;# tags

start_cluster 3 0 {tags {external:skip cluster}} {

test "CLUSTER RESET HARD makes the other nodes forget the node" {
    set old_id [R 2 CLUSTER MYID]

    # The node has a link to and a link from each of the two other nodes.
    wait_for_condition 1000 50 {
        [llength [R 2 CLUSTER LINKS]] == 4
    } else {
        fail "Node 2 does not have two links with each peer: [R 2 CLUSTER LINKS]"
    }

    assert_equal {OK} [R 2 CLUSTER RESET HARD]

    # No node lists the old node ID: the node itself took a new one, and the
    # other nodes dropped it.
    wait_for_condition 100 100 {
        [node_is_forgotten $old_id]
    } else {
        set known {}
        for {set j 0} {$j < [llength $::servers]} {incr j} {
            set node [cluster_get_node_by_id $j $old_id]
            if {$node ne {}} {
                lappend known "node $j has it with flags [join [dict get $node flags] ,]"
            }
        }
        fail "Node $old_id is still known after its CLUSTER RESET HARD: [join $known {; }]"
    }
}

} ;# start_cluster

start_cluster 3 4 {tags {external:skip cluster}} {

test "CLUSTER RESET HARD of a replica that still lists a replica of its own makes the other nodes forget the node" {
    # Nodes 3 and 6 replicate node 0.
    set old_id [R 0 CLUSTER MYID]
    set promoted_id [R 3 CLUSTER MYID]
    set down_id [R 6 CLUSTER MYID]
    wait_for_sync [srv -3 client] 500 100

    # Node 6 is down while node 3 takes over from node 0, so it never
    # announces node 3 as its primary.
    pause_process [srv -6 pid]
    assert_equal {OK} [R 3 CLUSTER FAILOVER]
    wait_for_condition 1000 50 {
        [s 0 role] eq {slave} &&
        [s -3 role] eq {master}
    } else {
        fail "Node 3 did not take over from node 0: node 0 is a [s 0 role], node 3 is a [s -3 role]"
    }

    # Every running node sees node 0 as a replica of node 3.
    wait_for_condition 1000 50 {
        [cluster_node_is_replica_of 0 $old_id $promoted_id] &&
        [cluster_node_is_replica_of 1 $old_id $promoted_id] &&
        [cluster_node_is_replica_of 2 $old_id $promoted_id] &&
        [cluster_node_is_replica_of 3 $old_id $promoted_id] &&
        [cluster_node_is_replica_of 4 $old_id $promoted_id] &&
        [cluster_node_is_replica_of 5 $old_id $promoted_id]
    } else {
        set views {}
        foreach j {0 1 2 3 4 5} {
            lappend views "node $j sees it as: [cluster_get_node_by_id $j $old_id]"
        }
        fail "Node 0 is not a replica of node 3 for every running node: [join $views {; }]"
    }

    # Node 0 is a replica, and in its own view node 6 still replicates it.
    # Node 3 owns the slots, so no election depends on node 0 staying known.
    assert {[cluster_node_is_replica_of 0 $down_id $old_id]}

    assert_equal {OK} [R 0 CLUSTER RESET HARD]
    assert {[R 0 CLUSTER MYID] ne $old_id}

    # No running node lists the old node ID. Node 6 is not asked: it is paused.
    wait_for_condition 100 100 {
        [cluster_get_node_by_id 1 $old_id] eq {} &&
        [cluster_get_node_by_id 2 $old_id] eq {} &&
        [cluster_get_node_by_id 3 $old_id] eq {} &&
        [cluster_get_node_by_id 4 $old_id] eq {} &&
        [cluster_get_node_by_id 5 $old_id] eq {}
    } else {
        set known {}
        foreach j {1 2 3 4 5} {
            set node [cluster_get_node_by_id $j $old_id]
            if {$node ne {}} {
                lappend known "node $j has it with flags [join [dict get $node flags] ,]"
            }
        }
        fail "Node $old_id is still known after its CLUSTER RESET HARD: [join $known {; }]"
    }
}

} ;# start_cluster
