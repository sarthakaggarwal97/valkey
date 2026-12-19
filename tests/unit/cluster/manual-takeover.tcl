# Manual takeover test

# Return 1 if every node knows all the nodes and sees a different config
# epoch for each of them.
proc config_epochs_are_unique {} {
    for {set id 0} {$id < [llength $::servers]} {incr id} {
        set epochs {}
        foreach n [get_cluster_nodes $id] {
            lappend epochs [dict get $n config_epoch]
        }
        if {[llength $epochs] != [llength $::servers]} {return 0}
        if {[llength [lsort -unique $epochs]] != [llength $epochs]} {return 0}
    }
    return 1
}

# A replica keeps the config epoch it had as a primary, and takes over with it
# when it is the greatest it knows. Make the replicas once all the nodes have
# different config epochs, so that none takes over with the epoch of another.
proc takeover_replica_allocation {masters replicas} {
    wait_for_condition 1000 50 {
        [config_epochs_are_unique]
    } else {
        for {set j 0} {$j < [llength $::servers]} {incr j} {
            puts "R $j cluster nodes output: [R $j cluster nodes]"
        }
        fail "Nodes did not get different config epochs"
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

} continuous_slot_allocation takeover_replica_allocation ;# start_cluster
