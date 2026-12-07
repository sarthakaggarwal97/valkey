# Sentinel tests that run under the main test suite. A sentinel does not log
# the "Server initialized" line that start_server waits for, so each test
# starts its own sentinel with spawn_sentinel.

# Start a sentinel that monitors the server at 127.0.0.1:$primary_port as
# "mymaster", with $extra_lines appended to its config file. Returns a dict
# with its pid and port, and the paths of its config file (conf), its log file
# (log) and the file its stdout and stderr go to (out). The sentinel is killed
# when the current test ends.
proc spawn_sentinel {primary_port {extra_lines {}}} {
    set dir [file normalize [tmpdir server.sentinel]]
    set port [find_available_port $::baseport $::portcount]
    set conf [file join $dir sentinel.conf]
    set log [file join $dir sentinel.log]
    set out [file join $dir sentinel.out]
    # A single sentinel can't reach a quorum of 2, so it never starts a
    # failover, which would bump its current epoch.
    write_file $conf [join [list \
        "port $port" \
        "bind 127.0.0.1" \
        "dir $dir" \
        "logfile $log" \
        "sentinel monitor mymaster 127.0.0.1 $primary_port 2" \
        {*}$extra_lines] "\n"]
    set pid [exec $::VALKEY_SERVER_BIN $conf --sentinel >& $out &]
    test_defer [list catch [list exec kill -9 $pid]]
    return [dict create pid $pid port $port conf $conf log $log out $out]
}

# Wait until the sentinel has either finished starting up or exited.
proc wait_for_sentinel_start_or_exit {sentinel} {
    wait_for_condition 300 100 {
        ![process_is_alive [dict get $sentinel pid]] ||
        [file_has_pattern [dict get $sentinel log] {Sentinel ID is}]
    } else {
        fail "Sentinel neither started nor exited, output: [read_file [dict get $sentinel out]]"
    }
}

# Make the sentinel save its state, and return the value that its config file
# has for the given "sentinel" directive.
proc sentinel_saved_state {client conf directive} {
    assert_equal OK [$client sentinel flushconfig]
    if {![regexp -line "^sentinel $directive (\\S+)\$" [read_file $conf] -> value]} {
        fail "No 'sentinel $directive' line in $conf: [read_file $conf]"
    }
    return $value
}

start_server {tags {"sentinel external:skip"}} {
    # The sentinels don't use TLS, so they monitor the plain TCP port.
    set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]

    test "Sentinel ignores a hello message with a negative epoch" {
        set sentinel [spawn_sentinel $primary_port]
        wait_for_sentinel_start_or_exit $sentinel
        if {![process_is_alive [dict get $sentinel pid]]} {
            fail "Sentinel did not start, output: [read_file [dict get $sentinel out]]"
        }
        set conf [dict get $sentinel conf]
        set s [valkey 127.0.0.1 [dict get $sentinel port] 0 0]
        test_defer [list $s close]

        set current_epoch [sentinel_saved_state $s $conf "current-epoch"]
        set config_epoch [sentinel_saved_state $s $conf "config-epoch mymaster"]

        # A hello is the sender's ip, port, run id and current epoch, then the
        # primary's name, ip, port and config epoch. Nothing listens on the
        # sender's port.
        set peer "127.0.0.1,[find_available_port $::baseport $::portcount],[string repeat a 40]"
        set primary "mymaster,127.0.0.1,$primary_port"

        # Sentinel handles a hello sent to it with PUBLISH before it replies.
        $s publish __sentinel__:hello "$peer,-1,$primary,$config_epoch"
        assert_equal $current_epoch [sentinel_saved_state $s $conf "current-epoch"]

        $s publish __sentinel__:hello "$peer,$current_epoch,$primary,-1"
        assert_equal $config_epoch [sentinel_saved_state $s $conf "config-epoch mymaster"]
    }

    test "Sentinel refuses to start with an invalid epoch in its config file" {
        foreach directive {
            "current-epoch -1"
            "current-epoch abc"
            "config-epoch mymaster -1"
            "config-epoch mymaster abc"
        } {
            set sentinel [spawn_sentinel $primary_port [list "sentinel $directive"]]
            wait_for_sentinel_start_or_exit $sentinel
            if {[process_is_alive [dict get $sentinel pid]]} {
                fail "Sentinel started with 'sentinel $directive' in its config file"
            }
            assert_match "*FATAL CONFIG FILE ERROR*sentinel $directive*" [read_file [dict get $sentinel out]]
        }
    }

    test "Sentinel refuses to start with an invalid leader epoch or a large negative epoch in its config file" {
        # strtoull() turns -9223372036854775809 into 9223372036854775807
        # without reporting an error.
        foreach directive {
            "leader-epoch mymaster -1"
            "leader-epoch mymaster abc"
            "current-epoch -9223372036854775809"
            "config-epoch mymaster -9223372036854775809"
        } {
            set sentinel [spawn_sentinel $primary_port [list "sentinel $directive"]]
            wait_for_sentinel_start_or_exit $sentinel
            if {[process_is_alive [dict get $sentinel pid]]} {
                fail "Sentinel started with 'sentinel $directive' in its config file"
            }
            assert_match "*FATAL CONFIG FILE ERROR*sentinel $directive*" [read_file [dict get $sentinel out]]
        }
    }

    test "Sentinel ignores a hello message with a NUL byte in an epoch" {
        set sentinel [spawn_sentinel $primary_port]
        wait_for_sentinel_start_or_exit $sentinel
        if {![process_is_alive [dict get $sentinel pid]]} {
            fail "Sentinel did not start, output: [read_file [dict get $sentinel out]]"
        }
        set conf [dict get $sentinel conf]
        set s [valkey 127.0.0.1 [dict get $sentinel port] 0 0]
        test_defer [list $s close]

        set current_epoch [sentinel_saved_state $s $conf "current-epoch"]
        set config_epoch [sentinel_saved_state $s $conf "config-epoch mymaster"]

        # Nothing listens on the sender's port.
        set peer "127.0.0.1,[find_available_port $::baseport $::portcount],[string repeat b 40]"
        set primary "mymaster,127.0.0.1,$primary_port"

        # Each epoch is a higher number, a NUL byte and then text, so it is
        # not a number. Read as a C string it is only the higher number.
        set bad_epoch "[expr {$current_epoch + 1}]\x00tail"
        $s publish __sentinel__:hello "$peer,$bad_epoch,$primary,$config_epoch"
        assert_equal $current_epoch [sentinel_saved_state $s $conf "current-epoch"]

        set bad_epoch "[expr {$config_epoch + 1}]\x00tail"
        $s publish __sentinel__:hello "$peer,$current_epoch,$primary,$bad_epoch"
        assert_equal $config_epoch [sentinel_saved_state $s $conf "config-epoch mymaster"]
    }

    test "Sentinel refuses to start with a NUL byte in an epoch in its config file" {
        # The config file holds the escape sequence, which the config parser
        # turns into a NUL byte. Read as a C string each epoch is only 1.
        foreach {directive option} {
            {current-epoch "1\x00tail"} current-epoch
            {config-epoch mymaster "1\x00tail"} config-epoch
            {leader-epoch mymaster "1\x00tail"} leader-epoch
        } {
            set sentinel [spawn_sentinel $primary_port [list "sentinel $directive"]]
            wait_for_sentinel_start_or_exit $sentinel
            if {[process_is_alive [dict get $sentinel pid]]} {
                fail "Sentinel started with 'sentinel $directive' in its config file"
            }
            assert_match "*FATAL CONFIG FILE ERROR*Malformed epoch in $option option*" [read_file [dict get $sentinel out]]
        }
    }
}
