start_server {tags {"shutdown external:skip"}} {
    test {Temp rdb will be deleted if we use bg_unlink when shutdown} {
        for {set i 0} {$i < 20} {incr i} {
            r set $i $i
        }
        r config set rdb-key-save-delay 10000000

        # Child is dumping rdb
        r bgsave
        wait_for_condition 1000 10 {
            [s rdb_bgsave_in_progress] eq 1
        } else {
            fail "bgsave did not start in time"
        }
        set dir [lindex [r config get dir] 1]
        set child_pid [get_child_pid 0]
        set temp_rdb [file join [lindex [r config get dir] 1] temp-${child_pid}.rdb]
        # Temp rdb must exist; the child creates it shortly after fork, so poll
        wait_for_condition 50 100 {
            [file exists $temp_rdb]
        } else {
            fail "temp rdb file was not created"
        }

        catch {r shutdown nosave}
        # Make sure the server was killed
        catch {set rd [valkey_deferring_client]} e
        assert_match {*connection refused*} $e

        # Temp rdb file must be deleted (bg_unlink runs in a bio thread, so poll)
        wait_for_condition 50 100 {
            ![file exists $temp_rdb]
        } else {
            fail "temp rdb file was not deleted on shutdown"
        }
    }
}

start_server {tags {"shutdown external:skip"} overrides {save {900 1}}} {
    test {SHUTDOWN ABORT can cancel SIGTERM} {
        r debug pause-cron 1
        set pid [s process_id]
        exec kill -SIGTERM $pid
        after 10;               # Give signal handler some time to run
        r shutdown abort
        verify_log_message 0 "*Shutdown manually aborted*" 0
        r debug pause-cron 0
        r ping
    } {PONG}

    test {Temp rdb will be deleted in signal handle} {
        for {set i 0} {$i < 20} {incr i} {
            r set $i $i
        }
        # It will cost 2s (20 * 100ms) to dump rdb
        r config set rdb-key-save-delay 100000

        set pid [s process_id]
        set temp_rdb [file join [lindex [r config get dir] 1] temp-${pid}.rdb]

        # trigger a shutdown which will save an rdb
        exec kill -SIGINT $pid
        # Wait for creation of temp rdb
        wait_for_condition 50 10 {
            [file exists $temp_rdb]
        } else {
            fail "Can't trigger rdb save on shutdown"
        }

        # Insist on immediate shutdown, temp rdb file must be deleted
        exec kill -SIGINT $pid
        # wait for the rdb file to be deleted
        wait_for_condition 50 10 {
            ![file exists $temp_rdb]
        } else {
            fail "Can't delete rdb temp file on shutdown"
        }
    }
}

start_server {tags {"shutdown external:skip"} overrides {save {900 1}}} {
    set pid [s process_id]
    set dump_rdb [file join [lindex [r config get dir] 1] dump.rdb]

    test {RDB save will be failed in shutdown} {
        for {set i 0} {$i < 20} {incr i} {
            r set $i $i
        }

        # create a folder called 'dump.rdb' to trigger temp-rdb rename failure
        # and it will cause rdb save to fail eventually.
        if {[file exists $dump_rdb]} {
            exec rm -f $dump_rdb
        }
        exec mkdir -p $dump_rdb
    }
    test {SHUTDOWN will abort if rdb save failed on signal} {
        # trigger a shutdown which will save an rdb
        exec kill -SIGINT $pid
        wait_for_log_messages 0 {"*Error trying to save the DB, can't exit*"} 0 100 10
    }
    test {SHUTDOWN will abort if rdb save failed on shutdown command} {
        catch {[r shutdown]} err
        assert_match {*Errors trying to SHUTDOWN*} $err
        # make sure the server is still alive
        assert_equal [r ping] {PONG}
    }
    test {SHUTDOWN can proceed if shutdown command was with nosave} {
        catch {[r shutdown nosave]}
        wait_for_log_messages 0 {"*ready to exit, bye bye*"} 0 100 10
    }
    test {Clean up rdb same named folder} {
        exec rm -r $dump_rdb
    }
}


start_server {tags {"shutdown external:skip"} overrides {appendonly no}} {
    test {SHUTDOWN SIGTERM will abort if there's an initial AOFRW - default} {
        r config set shutdown-on-sigterm default
        r config set rdb-key-save-delay 10000000
        for {set i 0} {$i < 10} {incr i} {
            r set $i $i
        }

        r config set appendonly yes
        wait_for_condition 1000 10 {
            [s aof_rewrite_in_progress] eq 1
        } else {
            fail "aof rewrite did not start in time"
        }

        set pid [s process_id]
        exec kill -SIGTERM $pid
        wait_for_log_messages 0 {"*Writing initial AOF, can't exit*"} 0 1000 10

        r config set shutdown-on-sigterm force
    }
}

start_server {tags {"shutdown scripting external:skip"}} {
    test {SIGTERM shuts down the server while a script is busy} {
        set pid [s process_id]
        r config set busy-reply-threshold 10

        set rd [valkey_deferring_client]
        test_defer [list $rd close]
        # The script never writes and never returns.
        $rd eval {while true do end} 0
        # On failure, stop the server that the script would keep busy.
        test_defer_fail {catch {r shutdown nosave}}
        wait_for_condition 50 100 {
            [catch {r ping} e] == 1 && [string match {BUSY*} $e]
        } else {
            fail "Server did not enter the BUSY state, PING replied: $e"
        }

        exec kill -SIGTERM $pid
        wait_for_condition 50 100 {
            ![is_alive $pid]
        } else {
            fail "Server $pid is still running after SIGTERM while a script is busy"
        }
        verify_log_message 0 "*ready to exit, bye bye*" 0
    }
}

start_server {tags {"shutdown scripting external:skip"} overrides {save {900 1}}} {
    test {SIGTERM with shutdown-on-sigterm nosave shuts down the server while a busy script has written} {
        set pid [s process_id]
        set dump_rdb [file join [lindex [r config get dir] 1] dump.rdb]
        r config set busy-reply-threshold 10
        # SIGTERM is configured to do what SHUTDOWN NOSAVE does, which is
        # allowed while a script is busy.
        r config set shutdown-on-sigterm nosave

        set rd [valkey_deferring_client]
        test_defer [list $rd close]
        # The script writes and then never returns.
        $rd eval {redis.call('set', KEYS[1], 'y'); while true do end} 1 x
        # On failure, stop the server that the script would keep busy.
        test_defer_fail {catch {r shutdown nosave}}
        wait_for_condition 50 100 {
            [catch {r ping} e] == 1 && [string match {BUSY*} $e]
        } else {
            fail "Server did not enter the BUSY state, PING replied: $e"
        }
        # A script that has written can't be killed.
        assert_error {UNKILLABLE*} {r script kill}

        exec kill -SIGTERM $pid
        wait_for_condition 50 100 {
            ![is_alive $pid]
        } else {
            fail "Server $pid is still running after SIGTERM with shutdown-on-sigterm nosave while a busy script has written"
        }
        verify_log_message 0 "*ready to exit, bye bye*" 0
        # The write of the script that didn't complete must not be saved.
        verify_no_log_message 0 "*Saving the final RDB snapshot*" 0
        assert_equal 0 [file exists $dump_rdb]
    }
}

start_server {tags {"shutdown scripting repl external:skip"}} {
    start_server {} {
        test {SIGTERM with shutdown-on-sigterm nosave doesn't wait for a lagging replica while a busy script has written} {
            set primary [srv -1 client]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set primary_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            $primary config set busy-reply-threshold 10
            $primary config set shutdown-on-sigterm nosave

            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # A paused replica doesn't acknowledge the write.
            pause_process $replica_pid
            $primary set k 1

            set rd [valkey_deferring_client -1]
            test_defer [list $rd close]
            # The script writes and then never returns.
            $rd eval {redis.call('set', KEYS[1], 'y'); while true do end} 1 x
            # On failure, stop the primary that the script would keep busy.
            test_defer_fail {catch {exec kill -SIGKILL $primary_pid}}
            wait_for_condition 50 100 {
                [catch {$primary ping} e] == 1 && [string match {BUSY*} $e]
            } else {
                fail "Primary did not enter the BUSY state, PING replied: $e"
            }

            exec kill -SIGTERM $primary_pid
            wait_for_condition 50 100 {
                ![is_alive $primary_pid]
            } else {
                fail "Primary $primary_pid is still running after SIGTERM with shutdown-on-sigterm nosave while a busy script has written and a replica is lagging"
            }
            # The wait for replicas pauses replication, which isn't possible
            # while the script still has its writes to propagate.
            verify_no_log_message -1 "*Waiting for replicas before shutting down*" 0
            verify_log_message -1 "*0 of 1 replicas are in sync*" 0
            verify_log_message -1 "*ready to exit, bye bye*" 0
        }
    }
}

start_server {tags {"shutdown scripting repl external:skip"}} {
    start_server {} {
        test {SIGTERM with shutdown-on-sigterm nosave shuts down the server when a busy script that has written returns while a replica is lagging} {
            set primary [srv -1 client]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set primary_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            $primary config set busy-reply-threshold 10
            $primary config set shutdown-on-sigterm nosave
            $primary config set shutdown-timeout 1; # second

            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # A paused replica doesn't acknowledge the write.
            pause_process $replica_pid
            $primary set k 1

            set rd [valkey_deferring_client -1]
            test_defer [list $rd close]
            # The script writes, stays busy for as long as no shutdown is
            # waiting for replicas, and then returns. A busy script is not
            # always one that never returns.
            $rd eval {
                redis.call('set', KEYS[1], 'y')
                while not string.find(redis.call('info', 'server'), 'shutdown_in_milliseconds', 1, true) do
                    for i = 1, 100000 do end
                end
                return 'done'
            } 1 x
            # On failure, stop the primary that the script would keep busy.
            test_defer_fail {catch {exec kill -SIGKILL $primary_pid}}
            wait_for_condition 50 100 {
                [catch {$primary ping} e] == 1 && [string match {BUSY*} $e]
            } else {
                fail "Primary did not enter the BUSY state, PING replied: $e"
            }

            exec kill -SIGTERM $primary_pid
            wait_for_condition 100 100 {
                ![is_alive $primary_pid]
            } else {
                fail "Primary $primary_pid is still running after SIGTERM with shutdown-on-sigterm nosave while a replica is lagging and the busy script that has written returned"
            }
            # The primary completed the shutdown, it didn't crash.
            verify_log_message -1 "*ready to exit, bye bye*" 0
        }
    }
}

start_server {tags {"shutdown scripting repl external:skip"}} {
    start_server {} {
        test {SIGTERM with shutdown-on-sigterm nosave shuts down the server while a busy script keeps writing and a replica is lagging} {
            set primary [srv -1 client]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set primary_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            $primary config set busy-reply-threshold 10
            $primary config set shutdown-on-sigterm nosave
            $primary config set shutdown-timeout 1; # second

            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # A paused replica doesn't acknowledge the write.
            pause_process $replica_pid
            $primary set k 1

            set rd [valkey_deferring_client -1]
            test_defer [list $rd close]
            # The script never returns by itself and writes on every iteration.
            $rd eval {
                while true do
                    redis.call('incr', KEYS[1])
                    for i = 1, 100000 do end
                end
            } 1 x
            # On failure, stop the primary that the script would keep busy.
            test_defer_fail {catch {exec kill -SIGKILL $primary_pid}}
            wait_for_condition 50 100 {
                [catch {$primary ping} e] == 1 && [string match {BUSY*} $e]
            } else {
                fail "Primary did not enter the BUSY state, PING replied: $e"
            }

            exec kill -SIGTERM $primary_pid
            wait_for_condition 100 100 {
                ![is_alive $primary_pid]
            } else {
                fail "Primary $primary_pid is still running after SIGTERM with shutdown-on-sigterm nosave while a replica is lagging and a busy script keeps writing"
            }
            # The primary completed the shutdown, it didn't crash.
            verify_log_message -1 "*ready to exit, bye bye*" 0
        }
    }
}

start_server {tags {"shutdown scripting repl external:skip"}} {
    start_server {} {
        test {SIGTERM with shutdown-on-sigterm nosave kills a busy script that has not written and waits for a lagging replica} {
            set primary [srv -1 client]
            set primary_host [srv -1 host]
            set primary_port [srv -1 port]
            set primary_pid [srv -1 pid]
            set replica [srv 0 client]
            set replica_pid [srv 0 pid]

            $primary config set busy-reply-threshold 10
            $primary config set shutdown-on-sigterm nosave
            $primary config set shutdown-timeout 1; # second

            $replica replicaof $primary_host $primary_port
            wait_for_sync $replica

            # A paused replica doesn't acknowledge the write.
            pause_process $replica_pid
            $primary set k 1

            set rd [valkey_deferring_client -1]
            test_defer [list $rd close]
            # The script never writes and never returns.
            $rd eval {while true do end} 0
            # On failure, stop the primary that the script would keep busy.
            test_defer_fail {catch {exec kill -SIGKILL $primary_pid}}
            wait_for_condition 50 100 {
                [catch {$primary ping} e] == 1 && [string match {BUSY*} $e]
            } else {
                fail "Primary did not enter the BUSY state, PING replied: $e"
            }

            exec kill -SIGTERM $primary_pid
            # The primary gives up waiting for the replica after shutdown-timeout.
            wait_for_condition 100 100 {
                ![is_alive $primary_pid]
            } else {
                fail "Primary $primary_pid is still running after SIGTERM with shutdown-on-sigterm nosave while a busy script has not written and a replica is lagging"
            }
            # The script was killed, so the shutdown is the one done outside
            # a script, which waits for the replica.
            verify_log_message -1 "*Killing the busy script to shut down*" 0
            verify_log_message -1 "*Waiting for replicas before shutting down*" 0
            verify_log_message -1 "*0 of 1 replicas are in sync*" 0
            verify_log_message -1 "*ready to exit, bye bye*" 0
        }
    }
}
