proc wait_for_io_threads_to_go_idle {} {
    set io_threads_always_active [dict get [r config get io-threads-always-active] io-threads-always-active]
    if {$io_threads_always_active eq {yes}} {
        # Polling INFO while io-threads-always-active is enabled wakes the
        # workers in afterSleep(), so observe the idle transition with that
        # policy disabled and then restore the original test setting.
        assert_equal {OK} [r config set io-threads-always-active no]
    }

    set errcode [catch {
        wait_for_condition 1000 50 {
            [getInfoProperty [r info server] io_threads_active] eq 0
        } else {
            fail "Failed to wait until no io_threads are active"
        }
    } result]

    if {$io_threads_always_active eq {yes}} {
        assert_equal {OK} [r config set io-threads-always-active yes]
    }
    if {$errcode != 0} {
        return -code $errcode $result
    }
}

proc activate_io_threads_and_wait {} {
    set server_pid [s process_id]
    set client_count 16
    set requests_per_client 32
    for {set i 0} {$i < $client_count} {incr i} {
        set rd($i) [valkey_deferring_client]
    }
    r set a 0
    # Create a batch of commands by suspending the server for a while
    # before responding to the first command
    pause_process $server_pid
    # Send a pipeline of INCR commands for all clients except the first.
    for {set i 1} {$i < $client_count} {incr i} {
        for {set j 0} {$j < $requests_per_client} {incr j} {
            $rd($i) incr a
        }
        $rd($i) flush
    }
    # Resume the server
    resume_process $server_pid

    # Wait until all the client commands have executed
    wait_for_condition 1000 50 {
        [r get a] eq [expr {($client_count - 1) * $requests_per_client}]
    } else {
        fail "Failed to apply the incr command for all clients"
    }

    for {set i 0} {$i < $client_count} {incr i} {
        $rd($i) close
    }

    wait_for_io_threads_to_go_idle
}

# Returns 1 if every running IO thread has reported some active time.
proc all_io_threads_were_active {} {
    set info [r info]
    set io_threads_count [dict get [r config get io-threads] io-threads]
    for {set i 1} {$i < $io_threads_count} {incr i} {
        if {[getInfoProperty $info used_active_time_io_thread_$i] <= 0} {
            return 0
        }
    }
    return 1
}

# Sends one batch of jobs to the IO threads. Returns 1 if every running IO
# thread has reported some active time.
proc activate_io_threads_and_check {} {
    activate_io_threads_and_wait
    return [all_io_threads_were_active]
}

start_server {config "minimal.conf" tags {"external:skip" "valgrind:skip"} overrides {enable-debug-command {yes} io-threads 3}} {
    # Skip if non io-threads mode - as it is relevant only for io-threads mode
    assert_equal {io-threads 3} [r config get io-threads]
    test {Force the use of IO threads and assert active IO thread usage} {
        # Ensure all configured IO threads activate on any event, bypassing CPU-based ignition thresholds.
        r config set io-threads-always-active yes
        # All read and write jobs go to a shared queue that any awake IO
        # thread can take from. On a busy host, the threads that wake first
        # can empty the queue before the last thread runs, so one batch may
        # not reach every thread. Send batches until each thread has
        # processed at least one job.
        wait_for_condition 10 0 {
            [activate_io_threads_and_check]
        } else {
            fail "Not every IO thread processed a job: [r info cpu]"
        }
        set info [r info]
        set io_threads_count [dict get [r config get io-threads] io-threads]
        # Check that there is no field for a thread that is not running.
        assert_equal [getInfoProperty $info used_active_time_io_thread_$io_threads_count] {}

        # Adjust io-threads to a lower value and assert that active io_threads fields are >= values found initially
        assert_equal {OK} [r config set io-threads 1]
        set info [r info]
        wait_for_io_threads_to_go_idle
        set used_active_time_1 [getInfoProperty $info used_active_time_io_thread_1]
        assert_equal $used_active_time_1 {}

        # Re-adjust io-threads to the previous value.
        assert_equal {OK} [r config set io-threads 3]

        set info [r info]
        for {set i 1} {$i <= $io_threads_count} {incr i} {
            set used_active_time [getInfoProperty $info used_active_time_io_thread_$i]
            if {$i < $io_threads_count} {
                # Assert active thread usage isn't reset to 0.
                assert_morethan $used_active_time 0
            } else {
                assert_equal $used_active_time {}
            }
        }

        # Verify idle time is never attributed to used_active_time_io_thread:
        # the counter must stay flat while the workers are parked, and
        # reactivating them must not absorb the parked interval retroactively.
        set sleep_time_ms 1000
        # Park the workers for the idle window. With io-threads-always-active
        # enabled, the INFO reads below would wake them in afterSleep() (see
        # #3509), so disable it while sampling.
        assert_equal {OK} [r config set io-threads-always-active no]
        wait_for_io_threads_to_go_idle
        array set pre_sleep_active_times {}
        set idle_start_ms [clock milliseconds]
        set info [r info]
        for {set i 1} {$i < $io_threads_count} {incr i} {
            set pre_sleep_active_times($i) [getInfoProperty $info used_active_time_io_thread_$i]
        }
        after $sleep_time_ms

        # Step 1: parked workers must not accumulate active time (#3727).
        set info [r info]
        for {set i 1} {$i <= $io_threads_count} {incr i} {
            set used_active_time [getInfoProperty $info used_active_time_io_thread_$i]
            if {$i < $io_threads_count} {
                assert {($used_active_time - $pre_sleep_active_times($i)) < ($sleep_time_ms/1000.0)}
            } else {
                assert_equal $used_active_time {}
            }
        }

        # Step 2: reactivate the workers and verify wakeup did not count the
        # parked interval. Bound the delta by measured wall-clock time minus
        # the parked window, so slow runs (sanitizer) inflate both sides.
        assert_equal {OK} [r config set io-threads-always-active yes]
        activate_io_threads_and_wait
        set info [r info]
        set elapsed_sec [expr {([clock milliseconds] - $idle_start_ms) / 1000.0}]
        for {set i 1} {$i < $io_threads_count} {incr i} {
            set used_active_time [getInfoProperty $info used_active_time_io_thread_$i]
            assert {($used_active_time - $pre_sleep_active_times($i)) < ($elapsed_sec - $sleep_time_ms/1000.0)}
        }
    }
}

start_server {config "minimal.conf" tags {"external:skip" "valgrind:skip"} overrides {io-threads 5}} {
    # A queued command whose argc violates its arity used to be handed to
    # getKeysFromCommand() by the prefetch path, which assumes the arity check
    # has already passed. GET with argc 1 panicked on the legacy range spec;
    # EVAL and MIGRATE read past the end of argv.
    test {Pipelined commands with bad arity do not reach the key prefetcher} {
        assert_equal {OK} [r config set io-threads-always-active yes]
        activate_io_threads_and_wait

        set server_pid [s process_id]
        set rd [valkey_deferring_client]

        # Suspend the server so the whole pipeline arrives in a single read and
        # is parsed into the client's command queue, which is the path that
        # skipped the arity check.
        pause_process $server_pid
        $rd ping
        $rd get
        $rd eval x
        $rd migrate a b
        $rd flush
        resume_process $server_pid

        assert_equal {PONG} [$rd read]
        assert_error "ERR wrong number of arguments*" {$rd read}
        assert_error "ERR wrong number of arguments*" {$rd read}
        assert_error "ERR wrong number of arguments*" {$rd read}
        $rd close

        assert_equal {PONG} [r ping]
    }
}

proc ignite_io_threads_by_load {} {
    for {set i 0} {$i < 60} {incr i} {
        r debug sleep 0.1
        if {[getInfoProperty [r info server] io_threads_active] eq 1} return
    }
    fail "IO threads did not ignite under main-thread load"
}

proc assert_io_threads_stay_idle {ms} {
    set end [expr {[clock milliseconds] + $ms}]
    while {[clock milliseconds] < $end} {
        assert_equal 0 [getInfoProperty [r info server] io_threads_active]
        after 100
    }
}

start_server {config "minimal.conf" tags {"external:skip" "valgrind:skip"} overrides {enable-debug-command {yes} io-threads 4 io-threads-always-active no}} {
    test {IO threads stay idle after scaling back to one thread} {
        ignite_io_threads_by_load
        wait_for_io_threads_to_go_idle
        assert_io_threads_stay_idle 2000
        ignite_io_threads_by_load
    }

    test {IO threads stay idle after CONFIG SET io-threads while active} {
        ignite_io_threads_by_load
        assert_equal {OK} [r config set io-threads 3]
        assert_io_threads_stay_idle 2000
    }
}

start_server {config "minimal.conf" tags {"scripting" "external:skip" "valgrind:skip"} overrides {io-threads 5 io-threads-always-active yes busy-reply-threshold 1}} {
    # Use a long-running Lua script to reproduce the crash when disabling
    # prefetching. See PR 4803 for other affected scenarios.
    test {Disabling prefetching during reentrant batch processing does not free an active batch} {
        set server_pid [s process_id]

        set cfg [valkey_deferring_client]
        set ev [valkey_deferring_client]
        set rds {}
        for {set i 0} {$i < 16} {incr i} {
            lappend rds [valkey_deferring_client]
        }

        for {set round 0} {$round < 50} {incr round} {
            if {[catch {r config set prefetch-batch-max-size 16} res]} {
                fail "server is gone at round $round: $res"
            }
            assert_equal {OK} $res

            pause_process $server_pid

            [lindex $rds 0] get a
            $cfg config set prefetch-batch-max-size 0
            $ev eval {local x = 0 for i=1,2000000 do x = x + i end return x} 0
            foreach rd [lrange $rds 1 end] {
                $rd get a
            }

            resume_process $server_pid
            assert_equal 2000001000000 [$ev read]

            if {[catch {$cfg read} res]} {
                assert_match "BUSY*" $res
            } else {
                assert_equal {OK} $res
            }
            foreach rd $rds {
                if {[catch {$rd read} res]} {
                    assert_match "BUSY*" $res
                } else {
                    assert_equal {} $res
                }
            }
        }

        foreach rd [list $cfg $ev {*}$rds] {
            $rd close
        }
        assert_equal {PONG} [r ping]
    }
}

# Returns a deferring client that the main thread reads itself, as it does for a
# SCRIPT DEBUG client. SCRIPT DEBUG has to be the first command on the connection,
# as it is refused while a reply is still unsent.
proc main_thread_read_client {} {
    set rd [valkey_deferring_client_by_addr [srv 0 host] [srv 0 port]]
    $rd script debug yes
    assert_equal {OK} [$rd read]
    return $rd
}

proc wait_for_busy_script {} {
    wait_for_condition 50 100 {
        [catch {r ping} e] == 1 && [string match {BUSY*} $e]
    } else {
        fail "Script did not become busy: $e"
    }
}

# A single IO thread completes the reads in the order the commands were sent while
# the server was paused, and the blocker's DEBUG SLEEP holds the main thread until
# all of them are complete.
start_server {tags {"scripting" "network" "needs:debug" "external:skip"} overrides {io-threads 2 io-threads-always-active yes busy-reply-threshold 10}} {
    test {Client queued behind a busy script in the commands batch gets a BUSY reply} {
        set server_pid [s process_id]
        set ev [valkey_deferring_client]
        set rd [valkey_deferring_client]
        set blocker [main_thread_read_client]
        test_defer_fail {catch {r script kill}}

        # The main thread takes EVAL and PING from the IO thread in one batch.
        pause_process $server_pid
        $ev eval {while true do end} 0
        $rd ping
        $blocker debug sleep 0.2
        resume_process $server_pid
        assert_equal {OK} [$blocker read]

        wait_for_busy_script
        assert_equal {OK} [r script kill]

        assert_error {BUSY*} {$rd read}
        assert_error {*Script killed by user with SCRIPT KILL*} {$ev read}
        foreach client [list $ev $rd $blocker] {
            $client close
        }
        assert_equal {PONG} [r ping]
    }

    test {Clients whose write completes along with a busy script's read get a BUSY reply} {
        set server_pid [s process_id]
        set rds {}
        for {set i 0} {$i < 15} {incr i} {
            lappend rds [valkey_deferring_client]
        }
        set sleeper [valkey_deferring_client]
        set ev [valkey_deferring_client]
        set blocker [main_thread_read_client]
        test_defer_fail {catch {r script kill}}

        # The main thread takes 16 completed IO jobs at a time. The first 16 are the
        # PINGs and the sleeper's DEBUG SLEEP, which gives the IO thread time to write
        # the PONGs. Those writes are then taken together with the EVAL.
        pause_process $server_pid
        foreach rd $rds {
            $rd ping
        }
        $sleeper debug sleep 0.1
        $ev eval {while true do end} 0
        $blocker debug sleep 0.2
        resume_process $server_pid
        assert_equal {OK} [$blocker read]
        assert_equal {OK} [$sleeper read]
        foreach rd $rds {
            assert_equal {PONG} [$rd read]
        }

        wait_for_busy_script
        foreach rd $rds {
            $rd ping
        }
        # The reply shows that the server has handled the PINGs sent before it.
        assert_error {BUSY*} {r ping}
        assert_equal {OK} [r script kill]

        foreach rd $rds {
            assert_error {BUSY*} {$rd read}
        }
        assert_error {*Script killed by user with SCRIPT KILL*} {$ev read}
        foreach client [list $ev $sleeper $blocker {*}$rds] {
            $client close
        }
        assert_equal {PONG} [r ping]
    }
}
