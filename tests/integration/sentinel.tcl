# Tests of a single Sentinel, started by the test itself. The tests of a group
# of Sentinels with a primary and its replicas are in tests/sentinel.

# Start a Sentinel with the lines of 'config' as its config file, and return
# its pid. Its config file, stdout and stderr are in 'dir'. It is killed when
# the current test ends.
proc spawn_sentinel {dir config} {
    set conf [file join $dir sentinel.conf]
    write_file $conf [join $config "\n"]
    set pid [exec $::VALKEY_SERVER_BIN $conf --sentinel \
                 > [file join $dir stdout] 2> [file join $dir stderr] &]
    test_defer [list catch [list exec kill -9 $pid]]
    return $pid
}

# Return 1 if a Sentinel replies to PING on 'port'. The Sentinels of these tests
# listen without TLS, also when the servers of the test suite use TLS.
proc sentinel_is_up {port} {
    if {[catch {valkey 127.0.0.1 $port} link]} {
        return 0
    }
    set up [expr {![catch {$link ping}]}]
    $link close
    return $up
}

# Return the current epoch of a Sentinel. It is only visible in the config
# file, where the Sentinel saves its state.
proc sentinel_current_epoch {link conf} {
    assert_equal OK [$link sentinel flushconfig]
    if {![regexp -line {^sentinel current-epoch (\d+)$} [read_file $conf] -> epoch]} {
        fail "No current-epoch in $conf"
    }
    return $epoch
}

start_server {tags {"sentinel" "external:skip"}} {
    # The port of the server that a Sentinel without TLS connects to.
    if {$::tls} {
        set primary_port [srv 0 pport]
    } else {
        set primary_port [srv 0 port]
    }

    test "Sentinel ignores a hello message with a negative current epoch" {
        set dir [tmpdir sentinel]
        set port [find_available_port $::baseport $::portcount]
        spawn_sentinel $dir [list \
            "port $port" \
            "bind 127.0.0.1" \
            "sentinel monitor mymaster 127.0.0.1 $primary_port 2"]
        wait_for_condition 100 100 {
            [sentinel_is_up $port]
        } else {
            fail "Sentinel did not start: [read_file [file join $dir stdout]]"
        }
        set sentinel [valkey 127.0.0.1 $port]
        test_defer [list $sentinel close]
        set conf [file join $dir sentinel.conf]
        set epoch [sentinel_current_epoch $sentinel $conf]

        # The hello of a Sentinel that is not known yet, at an address where
        # nothing listens, with -1 as its current epoch. A Sentinel handles a
        # hello that is published to it before it replies.
        set hello_port [find_available_port $::baseport $::portcount]
        set runid 0123456789abcdef0123456789abcdef01234567
        $sentinel publish __sentinel__:hello \
            "127.0.0.1,$hello_port,$runid,-1,mymaster,127.0.0.1,$primary_port,0"

        assert_equal [sentinel_current_epoch $sentinel $conf] $epoch
    }

    test "Sentinel refuses to start with a negative current-epoch in its config file" {
        set dir [tmpdir sentinel]
        set port [find_available_port $::baseport $::portcount]
        set pid [spawn_sentinel $dir [list \
            "port $port" \
            "bind 127.0.0.1" \
            "sentinel current-epoch -1"]]

        # The Sentinel either exits because of its config file, or it starts.
        wait_for_condition 100 100 {
            ![process_is_alive $pid] || [sentinel_is_up $port]
        } else {
            fail "Sentinel neither exited nor started: [read_file [file join $dir stdout]]"
        }
        if {[process_is_alive $pid]} {
            fail "Sentinel started with current-epoch -1 in its config file"
        }
        assert_match "*FATAL CONFIG FILE ERROR*sentinel current-epoch -1*" \
            [read_file [file join $dir stderr]]
    }

    test "Sentinel ignores a hello message with a negative primary config epoch" {
        set dir [tmpdir sentinel]
        set port [find_available_port $::baseport $::portcount]
        spawn_sentinel $dir [list \
            "port $port" \
            "bind 127.0.0.1" \
            "sentinel monitor mymaster 127.0.0.1 $primary_port 2"]
        wait_for_condition 100 100 {
            [sentinel_is_up $port]
        } else {
            fail "Sentinel did not start: [read_file [file join $dir stdout]]"
        }
        set sentinel [valkey 127.0.0.1 $port]
        test_defer [list $sentinel close]

        # The hello of a Sentinel that is not known yet, at an address where
        # nothing listens, with -1 as the config epoch of the primary.
        set hello_port [find_available_port $::baseport $::portcount]
        set runid 0123456789abcdef0123456789abcdef01234567
        $sentinel publish __sentinel__:hello \
            "127.0.0.1,$hello_port,$runid,0,mymaster,127.0.0.1,$primary_port,-1"

        # The whole hello is dropped: the primary keeps its config epoch, and
        # the Sentinel of the hello is not added.
        set primary [$sentinel sentinel primary mymaster]
        assert_equal [dict get $primary config-epoch] 0
        assert_equal [dict get $primary num-other-sentinels] 0
    }

    foreach option {config-epoch leader-epoch} {
        test "Sentinel refuses to start with a negative $option in its config file" {
            set dir [tmpdir sentinel]
            set port [find_available_port $::baseport $::portcount]
            set pid [spawn_sentinel $dir [list \
                "port $port" \
                "bind 127.0.0.1" \
                "sentinel monitor mymaster 127.0.0.1 $primary_port 2" \
                "sentinel $option mymaster -1"]]

            # The Sentinel either exits because of its config file, or it starts.
            wait_for_condition 100 100 {
                ![process_is_alive $pid] || [sentinel_is_up $port]
            } else {
                fail "Sentinel neither exited nor started: [read_file [file join $dir stdout]]"
            }
            if {[process_is_alive $pid]} {
                fail "Sentinel started with $option -1 in its config file"
            }
            assert_match "*FATAL CONFIG FILE ERROR*sentinel $option mymaster -1*" \
                [read_file [file join $dir stderr]]
        }
    }

    test "Sentinel ignores a hello message with a NUL byte after the digits of its current epoch" {
        set dir [tmpdir sentinel]
        set port [find_available_port $::baseport $::portcount]
        spawn_sentinel $dir [list \
            "port $port" \
            "bind 127.0.0.1" \
            "sentinel monitor mymaster 127.0.0.1 $primary_port 2"]
        wait_for_condition 100 100 {
            [sentinel_is_up $port]
        } else {
            fail "Sentinel did not start: [read_file [file join $dir stdout]]"
        }
        set sentinel [valkey 127.0.0.1 $port]
        test_defer [list $sentinel close]
        set conf [file join $dir sentinel.conf]
        set epoch [sentinel_current_epoch $sentinel $conf]

        # The hello of a Sentinel that is not known yet, at an address where
        # nothing listens. Its current epoch is not a number: it is the digit
        # 7, a NUL byte, then "junk". A Sentinel handles a hello that is
        # published to it before it replies.
        set hello_port [find_available_port $::baseport $::portcount]
        set runid 0123456789abcdef0123456789abcdef01234567
        $sentinel publish __sentinel__:hello \
            "127.0.0.1,$hello_port,$runid,7\x00junk,mymaster,127.0.0.1,$primary_port,0"

        # The whole hello is dropped: the current epoch is unchanged, and the
        # Sentinel of the hello is not added.
        assert_equal [sentinel_current_epoch $sentinel $conf] $epoch
        assert_equal [dict get [$sentinel sentinel primary mymaster] num-other-sentinels] 0
    }

    test "Sentinel refuses to start with a NUL byte after the digits of current-epoch in its config file" {
        set dir [tmpdir sentinel]
        set port [find_available_port $::baseport $::portcount]
        # The quoted value is the digit 7, a NUL byte, then "junk".
        set pid [spawn_sentinel $dir [list \
            "port $port" \
            "bind 127.0.0.1" \
            {sentinel current-epoch "7\x00junk"}]]

        # The Sentinel either exits because of its config file, or it starts.
        wait_for_condition 100 100 {
            ![process_is_alive $pid] || [sentinel_is_up $port]
        } else {
            fail "Sentinel neither exited nor started: [read_file [file join $dir stdout]]"
        }
        if {[process_is_alive $pid]} {
            fail "Sentinel started with a NUL byte in the current-epoch of its config file"
        }
        assert_match {*FATAL CONFIG FILE ERROR*sentinel current-epoch "7\\x00junk"*} \
            [read_file [file join $dir stderr]]
    }

    test "Sentinel adopts the current epoch of a hello message with valid epochs" {
        set dir [tmpdir sentinel]
        set port [find_available_port $::baseport $::portcount]
        spawn_sentinel $dir [list \
            "port $port" \
            "bind 127.0.0.1" \
            "sentinel monitor mymaster 127.0.0.1 $primary_port 2"]
        wait_for_condition 100 100 {
            [sentinel_is_up $port]
        } else {
            fail "Sentinel did not start: [read_file [file join $dir stdout]]"
        }
        set sentinel [valkey 127.0.0.1 $port]
        test_defer [list $sentinel close]
        set conf [file join $dir sentinel.conf]
        assert_equal [sentinel_current_epoch $sentinel $conf] 0

        # The hello of a Sentinel that is not known yet, at an address where
        # nothing listens, with 5 as its current epoch. A Sentinel handles a
        # hello that is published to it before it replies.
        set hello_port [find_available_port $::baseport $::portcount]
        set runid 0123456789abcdef0123456789abcdef01234567
        $sentinel publish __sentinel__:hello \
            "127.0.0.1,$hello_port,$runid,5,mymaster,127.0.0.1,$primary_port,0"

        assert_equal [sentinel_current_epoch $sentinel $conf] 5
        assert_equal [dict get [$sentinel sentinel primary mymaster] num-other-sentinels] 1
    }
}
