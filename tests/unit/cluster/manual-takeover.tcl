# Manual takeover test

# Return 1 if all nodes agree on the config epoch of every node, and no two
# nodes have the same one.
proc config_epochs_are_unique {} {
    set numnodes [llength $::servers]
    for {set j 0} {$j < $numnodes} {incr j} {
        set view {}
        set epochs {}
        foreach n [get_cluster_nodes $j] {
            lappend view [list [dict get $n id] [dict get $n config_epoch]]
            lappend epochs [dict get $n config_epoch]
        }
        if {[llength [lsort -unique $epochs]] != $numnodes} {return 0}
        set view [lsort $view]
        if {$j == 0} {
            set first_view $view
        } elseif {$view ne $first_view} {
            return 0
        }
    }
    return 1
}

# A replica keeps the config epoch it got as a primary, out of reach of the
# collision resolution, and a takeover does not bump an epoch that is already
# the greatest. Attach the replicas only once no two nodes share an epoch.
proc replica_allocation_with_unique_epochs {masters replicas} {
    wait_for_condition 1000 50 {
        [config_epochs_are_unique]
    } else {
        fail "Config epoch collisions were not resolved, node 0 sees:\n[R 0 cluster nodes]"
    }
    default_replica_allocation $masters $replicas
}

start_cluster 5 5 {tags {external:skip cluster}} {

test "Cluster is up" {
    wait_for_cluster_state ok
}

test "Cluster is writable" {
    cluster_write_test [srv -1 port]
}

# For this test, disable replica failover until
# all of the primaries are confirmed killed. Otherwise
# there might be enough time to elect a replica.
set replica_ids { 5 6 7 }
foreach id $replica_ids {
    R $id config set cluster-replica-no-failover yes
}

set paused_pid [srv 0 pid]
set paused_pid1 [srv -1 pid]
set paused_pid2 [srv -2 pid]
test "Killing majority of master nodes" {
    pause_process $paused_pid
    pause_process $paused_pid1
    pause_process $paused_pid2
}

test "Cluster should eventually be down" {
    for {set j 0} {$j < [llength $::servers]} {incr j} {
        if {[process_is_paused [srv -$j pid]]} continue
        wait_for_condition 1000 50 {
            [CI $j cluster_state] eq "fail"
        } else {
            fail "Cluster node $j cluster_state:[CI $j cluster_state]"
        }
    }
}

test "Use takeover to bring slaves back" {
    foreach id $replica_ids {
        R $id cluster failover takeover
    }
}

test "Cluster should eventually be up again" {
    for {set j 0} {$j < [llength $::servers]} {incr j} {
        if {[process_is_paused [srv -$j pid]]} continue
        wait_for_condition 1000 50 {
            [CI $j cluster_state] eq "ok"
        } else {
            fail "Cluster node $j cluster_state:[CI $j cluster_state]"
        }
    }
}

test "Cluster is writable" {
    cluster_write_test [srv -4 port]
}

test "Instance #5, #6, #7 are now masters" {
    assert {[s -5 role] eq {master}}
    assert {[s -6 role] eq {master}}
    assert {[s -7 role] eq {master}}
}

test "Restarting the previously killed master nodes" {
    resume_process $paused_pid
    resume_process $paused_pid1
    resume_process $paused_pid2
}

test "Instance #0, #1, #2 gets converted into a slaves" {
    wait_for_condition 1000 50 {
        [s 0 role] eq {slave} && [s -1 role] eq {slave} && [s -2 role] eq {slave}
    } else {
        fail "Old masters not converted into slaves"
    }
}

} continuous_slot_allocation replica_allocation_with_unique_epochs ;# start_cluster
