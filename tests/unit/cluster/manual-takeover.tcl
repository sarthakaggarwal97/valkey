# Manual takeover test

# Return 1 if all the nodes agree on the config epoch of every node and no two
# nodes have the same one.
proc config_epoch_collisions_resolved {} {
    for {set j 0} {$j < [llength $::servers]} {incr j} {
        set epochs {}
        set view {}
        foreach n [get_cluster_nodes $j] {
            lappend epochs [dict get $n config_epoch]
            lappend view [list [dict get $n id] [dict get $n config_epoch]]
        }
        if {[llength [lsort -unique $epochs]] != [llength $epochs]} {return 0}
        set view [lsort $view]
        if {$j == 0} {set first_view $view}
        if {$view ne $first_view} {return 0}
    }
    return 1
}

# A replica keeps the config epoch it got as a primary, and a takeover does
# not generate a new one when that epoch is already the greatest. Wait for the
# collisions to be resolved so that no replica shares its epoch with a primary.
proc allocate_replicas_after_config_epoch_collisions {masters replicas} {
    wait_for_condition 1000 50 {
        [config_epoch_collisions_resolved]
    } else {
        for {set j 0} {$j < [llength $::servers]} {incr j} {
            puts "R $j cluster nodes output: [R $j cluster nodes]"
        }
        fail "Config epoch collisions between the nodes were not resolved"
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

} continuous_slot_allocation allocate_replicas_after_config_epoch_collisions ;# start_cluster
