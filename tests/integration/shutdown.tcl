# This test suite tests shutdown behavior.

test "Shutdown cleans up IO threads with pipelined commands" {
    start_server {overrides {save "" enable-module-command local io-threads 4 io-threads-always-active yes}} {
        set server_pid [srv 0 pid]
        set rd [valkey_deferring_client]

        # Avoid Lua's unload hook draining the IO queues before shutdown.
        set modules [lmap module [r module list] {dict get $module name}]
        if {[lsearch -exact $modules lua] != -1} {
            assert_equal {OK} [r module unload lua]
        }

        # Make the pipeline arrive in one read so SHUTDOWN can leave
        # batched argument-cleanup jobs queued.
        pause_process $server_pid
        for {set i 0} {$i < 200} {incr i} {
            $rd set shutdown-io-key:$i $i
        }
        $rd shutdown nosave
        $rd flush
        resume_process $server_pid

        wait_for_log_messages 0 {"*ready to exit, bye bye*"} 0 1000 20
        assert_equal 3 [count_log_message 0 "IO thread.*terminated"]
        assert_equal 0 [count_log_message 0 "BUG REPORT START"]
        $rd close
    }
} {} {external:skip}

# Fill up the OS socket send buffer for the replica connection 1M at a time.
# When the replication buffer memory increases beyond 2M (often after writing 4M
# or so), we assume it's because the OS socket send buffer can't swallow
# anymore.
proc fill_up_os_socket_send_buffer_for_repl {idx} {
    set i 0
    while {1} {
        incr i
        populate 1024 junk$i: 1024 $idx
        after 10
        set buf_size [s $idx mem_total_replication_buffers]
        if {$buf_size > 2*1024*1024} {
            break
        }
    }
}

foreach how {sigterm shutdown} {
    test "Shutting down master waits for replica to catch up ($how)" {
        start_server {overrides {save "" repl-backlog-size 1MB}} {
            start_server {overrides {save "" repl-backlog-size 1MB}} {
                set master [srv -1 client]
                set master_host [srv -1 host]
                set master_port [srv -1 port]
                set master_pid [srv -1 pid]
                set replica [srv 0 client]
                set replica_pid [srv 0 pid]

                # Config master.
                $master config set shutdown-timeout 300; # 5min for slow CI
                $master config set repl-backlog-size 1;  # small as possible
                $master config set hz 100;               # cron runs every 10ms

                # Config replica.
                $replica replicaof $master_host $master_port
                wait_for_sync $replica

                # Preparation: Set k to 1 on both master and replica.
                $master set k 1
                wait_for_ofs_sync $master $replica

                # Pause the replica.
                pause_process $replica_pid

                # Fill up the OS socket send buffer for the replica connection
                # to prevent the following INCR from reaching the replica via
                # the OS.
                fill_up_os_socket_send_buffer_for_repl -1

                # Incr k and immediately shutdown master.
                $master incr k
                switch $how {
                    sigterm {
                        exec kill -SIGTERM $master_pid
                    }
                    shutdown {
                        set rd [valkey_deferring_client -1]
                        $rd shutdown
                    }
                }
                wait_for_condition 50 100 {
                    [s -1 shutdown_in_milliseconds] > 0
                } else {
                    fail "Master not indicating ongoing shutdown."
                }

                # Wake up replica and check if master has waited for it.
                after 20; # 2 cron intervals
                resume_process $replica_pid
                wait_for_condition 300 1000 {
                    [$replica get k] eq 2
                } else {
                    fail "Master exited before replica could catch up."
                }

                # Check shutdown log messages on master
                wait_for_log_messages -1 {"*ready to exit, bye bye*"} 0 100 500
                assert_equal 0 [count_log_message -1 "*Lagging replica*"]
                verify_log_message -1 "*1 of 1 replicas are in sync*" 0
            }
        }
    } {} {repl external:skip}
}

test {Shutting down master waits for replica timeout} {
    start_server {overrides {save "" repl-backlog-size 1MB}} {
        start_server {overrides {save "" repl-backlog-size 1MB}} {
            set master [srv -1 client]
            set master_host [srv -1 host]
            set master_port [srv -1 port]
            set master_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            # Config master.
            $master config set shutdown-timeout 1; # second

            # Config replica.
            $replica replicaof $master_host $master_port
            wait_for_sync $replica

            # Preparation: Set k to 1 on both master and replica.
            $master set k 1
            wait_for_ofs_sync $master $replica

            # Pause the replica.
            pause_process $replica_pid

            # Fill up the OS socket send buffer for the replica connection to
            # prevent the following INCR k from reaching the replica via the OS.
            fill_up_os_socket_send_buffer_for_repl -1

            # Incr k and immediately shutdown master.
            $master incr k
            exec kill -SIGTERM $master_pid
            wait_for_condition 50 100 {
                [s -1 shutdown_in_milliseconds] > 0
            } else {
                fail "Master not indicating ongoing shutdown."
            }

            # Let master finish shutting down and check log.
            wait_for_log_messages -1 {"*ready to exit, bye bye*"} 0 100 100
            verify_log_message -1 "*Lagging replica*" 0
            verify_log_message -1 "*0 of 1 replicas are in sync*" 0

            # Wake up replica.
            resume_process $replica_pid
            assert_equal 1 [$replica get k]
        }
    }
} {} {repl external:skip}

test "Shutting down master waits for replica then fails" {
    start_server {overrides {save "" repl-backlog-size 1MB}} {
        start_server {overrides {save "" repl-backlog-size 1MB}} {
            set master [srv -1 client]
            set master_host [srv -1 host]
            set master_port [srv -1 port]
            set master_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            # Config master and replica.
            $replica replicaof $master_host $master_port
            wait_for_sync $replica

            # Pause the replica and write a key on master.
            pause_process $replica_pid
            $master incr k

            # Two clients call blocking SHUTDOWN in parallel.
            set rd1 [valkey_deferring_client -1]
            set rd2 [valkey_deferring_client -1]
            $rd1 shutdown
            $rd2 shutdown
            wait_for_condition 50 100 {
                [llength [lsearch -all [split [string trim [$master client list]] "\r\n"] *cmd=shutdown*]] == 2
            } else {
                fail "SHUTDOWN not called on all clients"
            }

            set info_clients [$master info clients]
            assert_match "*connected_clients:3*" $info_clients
            assert_match "*blocked_clients:2*" $info_clients

            # Start a very slow initial AOFRW, which will prevent shutdown.
            $master config set rdb-key-save-delay 30000000; # 30 seconds
            $master config set appendonly yes

            # Wake up replica, causing master to continue shutting down.
            resume_process $replica_pid

            # SHUTDOWN returns an error to both clients blocking on SHUTDOWN.
            catch { $rd1 read } e1
            catch { $rd2 read } e2
            assert_match "*Errors trying to SHUTDOWN. Check logs*" $e1
            assert_match "*Errors trying to SHUTDOWN. Check logs*" $e2
            $rd1 close
            $rd2 close

            # Check shutdown log messages on master.
            verify_log_message -1 "*1 of 1 replicas are in sync*" 0
            verify_log_message -1 "*Writing initial AOF, can't exit*" 0
            verify_log_message -1 "*Errors trying to shut down*" 0

            # Let master to exit fast, without waiting for the very slow AOFRW.
            catch {$master shutdown nosave force}
        }
    }
} {} {repl external:skip}

test "Shutting down master waits for replica then aborted" {
    start_server {overrides {save "" repl-backlog-size 1MB}} {
        start_server {overrides {save "" repl-backlog-size 1MB}} {
            set master [srv -1 client]
            set master_host [srv -1 host]
            set master_port [srv -1 port]
            set master_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            # Config master and replica.
            $replica replicaof $master_host $master_port
            wait_for_sync $replica

            # Pause the replica and write a key on master.
            pause_process $replica_pid
            $master incr k

            # Two clients call blocking SHUTDOWN in parallel.
            set rd1 [valkey_deferring_client -1]
            set rd2 [valkey_deferring_client -1]
            $rd1 shutdown
            $rd2 shutdown
            wait_for_condition 50 100 {
                [llength [lsearch -all [split [string trim [$master client list]] "\r\n"] *cmd=shutdown*]] == 2
            } else {
                fail "SHUTDOWN not called on all clients"
            }

            set info_clients [$master info clients]
            assert_match "*connected_clients:3*" $info_clients
            assert_match "*blocked_clients:2*" $info_clients

            # Abort the shutdown
            $master shutdown abort

            # Wake up replica, causing master to continue shutting down.
            resume_process $replica_pid

            # SHUTDOWN returns an error to both clients blocking on SHUTDOWN.
            catch { $rd1 read } e1
            catch { $rd2 read } e2
            assert_match "*Errors trying to SHUTDOWN. Check logs*" $e1
            assert_match "*Errors trying to SHUTDOWN. Check logs*" $e2
            $rd1 close
            $rd2 close

            # Check shutdown log messages on master.
            verify_log_message -1 "*Shutdown manually aborted*" 0
        }
    }
} {} {repl external:skip}

test "Shutting down primary wait for replica after previous block" {
    start_server {overrides {save "" repl-backlog-size 1MB}} {
        start_server {overrides {save "" repl-backlog-size 1MB}} {
            set primary [srv -1 client]
            set primary_deferring [valkey_deferring_client -1]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set primary_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            $primary_deferring BLPOP key 0.1

            # Config primary and replica.
            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # Pause the replica and write a key on primary.
            pause_process $replica_pid
            $primary incr k

            # Call shutdown.
            $primary_deferring shutdown

            wait_for_condition 100 100 {
                [string match "*connected_clients:2*" [$primary info clients]] && [string match "*blocked_clients:1*" [$primary info clients]]
            } else {
                set client_info [$primary info clients]
                fail "Shutdown did not trigger block. Current INFO CLIENTS output: $client_info"
            }

            # Wake up replica, causing primary to continue shutting down.
            resume_process $replica_pid
            $primary_deferring close

            # Check for crash.
            assert_equal [count_log_message -1 "*BUG REPORT START*"] 0
        }
    }
} {} {repl external:skip}

# Shut down a standalone primary with the failover flag while its replica is in
# sync, and check that the replica takes over with the data and the primary
# exits.
proc test_standalone_failover_on_shutdown {how} {
    start_server {overrides {save ""}} {
        start_server {overrides {save ""}} {
            set primary [srv -1 client]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set primary_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_host [srv 0 host]
            set replica_port [srv 0 port]

            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # Without replication pings the primary's offset only moves on a
            # write, so the replica stays in sync once it has acked them all.
            $primary config set repl-ping-replica-period 3600
            for {set i 0} {$i < 10} {incr i} {
                $primary incr k
            }
            wait_for_condition 100 100 {
                [check_replica_acked_ofs $primary $replica_host $replica_port]
            } else {
                fail "Replica did not ack the primary's offset: [$primary info replication]"
            }

            switch $how {
                sigterm {
                    $primary config set shutdown-on-sigterm failover
                    exec kill -SIGTERM $primary_pid
                }
                shutdown {
                    set rd [valkey_deferring_client -1]
                    $rd shutdown failover
                }
            }

            # Generous budget for loaded CI runners.
            wait_for_condition 100 200 {
                [s 0 role] eq {master}
            } else {
                fail "Replica was not promoted, role: [s 0 role], master_link_status: [s 0 master_link_status]"
            }
            assert_equal 10 [$replica get k]

            wait_for_log_messages -1 {"*ready to exit, bye bye*"} 0 100 100

            if {$how eq "shutdown"} {
                $rd close
            }
        }
    }
}

test "Shutting down standalone primary with failover promotes replica (shutdown)" {
    test_standalone_failover_on_shutdown shutdown
} {} {repl external:skip}

test "Shutting down standalone primary with failover promotes replica (sigterm)" {
    test_standalone_failover_on_shutdown sigterm
} {} {repl external:skip}

test "Shutting down standalone primary with failover waits for replica to catch up" {
    start_server {overrides {save ""}} {
        start_server {overrides {save ""}} {
            set primary [srv -1 client]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            $primary config set shutdown-timeout 300; # 5min for slow CI
            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # Pause the replica and write a key on the primary, so that the
            # replica lags when the shutdown starts.
            pause_process $replica_pid
            $primary incr k

            set rd [valkey_deferring_client -1]
            $rd shutdown failover
            wait_for_condition 50 100 {
                [s -1 master_failover_state] eq {waiting-for-sync}
            } else {
                fail "Failover on shutdown did not start, master_failover_state: [s -1 master_failover_state]"
            }

            # Wake up the replica: it catches up and takes over.
            resume_process $replica_pid
            wait_for_condition 100 200 {
                [s 0 role] eq {master}
            } else {
                fail "Replica was not promoted, role: [s 0 role], master_link_status: [s 0 master_link_status]"
            }
            assert_equal 1 [$replica get k]

            # The client blocked on SHUTDOWN gets no reply: the primary closes
            # the connection when it exits.
            catch { $rd read } e
            assert_match {I/O error reading reply} $e
            $rd close
            wait_for_log_messages -1 {"*ready to exit, bye bye*"} 0 100 100
        }
    }
} {} {repl external:skip}

test "Shutting down standalone primary with failover waits for replica then aborted" {
    start_server {overrides {save ""}} {
        start_server {overrides {save ""}} {
            set primary [srv -1 client]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            $primary config set shutdown-timeout 300; # 5min for slow CI
            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # Pause the replica and write a key on the primary, so that the
            # failover has no replica in sync to hand over to.
            pause_process $replica_pid
            $primary incr k

            set rd [valkey_deferring_client -1]
            $rd shutdown failover
            wait_for_condition 50 100 {
                [s -1 master_failover_state] eq {waiting-for-sync}
            } else {
                fail "Failover on shutdown did not start, master_failover_state: [s -1 master_failover_state]"
            }

            # Aborting the shutdown aborts its failover too.
            assert_equal {OK} [$primary shutdown abort]
            assert_equal {no-failover} [s -1 master_failover_state]
            catch { $rd read } e
            assert_match "*Errors trying to SHUTDOWN. Check logs*" $e
            $rd close

            # The primary keeps its role and accepts writes again.
            assert_equal 2 [$primary incr k]
            resume_process $replica_pid
            wait_for_condition 100 100 {
                [$replica get k] eq 2
            } else {
                fail "Replica did not catch up with the primary, k: [$replica get k]"
            }
            assert_equal {master} [s -1 role]
            assert_equal {slave} [s 0 role]
        }
    }
} {} {repl external:skip}
