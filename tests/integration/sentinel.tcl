# Sentinel has its own test suite in tests/sentinel. The tests in this file
# need one sentinel and no failover, so they start the sentinel themselves.

# Start a sentinel that monitors the given address as "myprimary". Returns a
# client for the sentinel and the path of its config file. The sentinel listens
# in plaintext only. Call it from inside a test: the sentinel is killed when
# that test ends.
proc start_sentinel {primary_host primary_port} {
    set dir [tmpdir server.sentinel]
    set port [find_available_port $::baseport $::portcount]
    set config_file [file join $dir sentinel.conf]
    write_file $config_file [join [list \
        "port $port" \
        "bind 127.0.0.1" \
        "sentinel monitor myprimary $primary_host $primary_port 2"] "\n"]

    set stdout [file join $dir stdout]
    set stderr [file join $dir stderr]
    set pid [spawn_server $::VALKEY_SERVER_BIN $config_file $stdout $stderr {--sentinel}]
    test_defer [list kill_server [dict create pid $pid stdout $stdout stderr $stderr]]

    wait_for_condition 1000 50 {
        [catch {set client [valkey 127.0.0.1 $port 0 0]}] == 0
    } else {
        fail "The sentinel did not start, its log is: [read_file $stdout] [read_file $stderr]"
    }
    test_defer [list $client close]
    return [list $client $config_file]
}

# Return the current epoch a sentinel saved in its config file.
proc sentinel_saved_epoch {config_file} {
    if {![regexp -line {^sentinel current-epoch (\S+)$} [read_file $config_file] -> epoch]} {
        fail "No current epoch in $config_file"
    }
    return $epoch
}

start_server {tags {"sentinel external:skip"}} {
    test "Sentinel ignores a hello message with a negative epoch" {
        # The sentinel is not set up for TLS, so it gets the plaintext port.
        set primary_host [srv 0 host]
        set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]
        lassign [start_sentinel $primary_host $primary_port] sentinel config_file

        # A hello message is ip,port,runid,current_epoch,primary_name,
        # primary_ip,primary_port,primary_config_epoch. The sender is made up:
        # nothing listens on its port.
        set sender "127.0.0.1,[find_available_port $::baseport $::portcount],[string repeat a 40]"
        set primary "myprimary,$primary_host,$primary_port"

        # Sentinel's PUBLISH processes the hello message before it replies.
        $sentinel publish __sentinel__:hello "$sender,5,$primary,0"
        assert_equal [sentinel_saved_epoch $config_file] 5

        $sentinel publish __sentinel__:hello "$sender,-1,$primary,0"
        assert_equal [sentinel_saved_epoch $config_file] 5

        $sentinel publish __sentinel__:hello "$sender,5,$primary,-1"
        assert_equal [dict get [$sentinel sentinel primary myprimary] config-epoch] 0
    }

    test "Sentinel rejects a negative epoch in its config file" {
        foreach directive {"current-epoch -1" "config-epoch myprimary -1"} {
            # The last line is not a sentinel directive, so loading always ends
            # in a config error, and the error quotes the first line refused.
            # The sentinel exits before it connects to the primary.
            set config_file [file join [tmpdir server.sentinel] sentinel.conf]
            write_file $config_file [join [list \
                "sentinel monitor myprimary 127.0.0.1 6379 2" \
                "sentinel $directive" \
                "sentinel no-such-directive"] "\n"]
            catch {exec $::VALKEY_SERVER_BIN $config_file --sentinel} err
            assert_match "*FATAL CONFIG FILE ERROR*>>> 'sentinel $directive'*" $err
        }
    }

    test "Sentinel ignores a hello message with a malformed epoch" {
        # The sentinel is not set up for TLS, so it gets the plaintext port.
        set primary_host [srv 0 host]
        set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]
        lassign [start_sentinel $primary_host $primary_port] sentinel config_file

        set sender "127.0.0.1,[find_available_port $::baseport $::portcount],[string repeat a 40]"
        set primary "myprimary,$primary_host,$primary_port"

        $sentinel publish __sentinel__:hello "$sender,5,$primary,0"
        assert_equal [sentinel_saved_epoch $config_file] 5

        # The negative epoch is too low for a signed 64 bit integer.
        foreach epoch {-9223372036854775809 6x} {
            $sentinel publish __sentinel__:hello "$sender,$epoch,$primary,0"
            assert_equal [sentinel_saved_epoch $config_file] 5

            $sentinel publish __sentinel__:hello "$sender,5,$primary,$epoch"
            assert_equal [dict get [$sentinel sentinel primary myprimary] config-epoch] 0
        }

        # A valid hello message from the same sender is still processed.
        $sentinel publish __sentinel__:hello "$sender,6,$primary,0"
        assert_equal [sentinel_saved_epoch $config_file] 6
    }

    test "Sentinel rejects a malformed epoch in its config file" {
        foreach directive {
            "current-epoch -9223372036854775809"
            "config-epoch myprimary 5x"
            "leader-epoch myprimary -1"
        } {
            # The last line is not a sentinel directive, so loading always ends
            # in a config error, and the error quotes the first line refused.
            set config_file [file join [tmpdir server.sentinel] sentinel.conf]
            write_file $config_file [join [list \
                "sentinel monitor myprimary 127.0.0.1 6379 2" \
                "sentinel $directive" \
                "sentinel no-such-directive"] "\n"]
            catch {exec $::VALKEY_SERVER_BIN $config_file --sentinel} err
            assert_match "*FATAL CONFIG FILE ERROR*>>> 'sentinel $directive'*" $err
        }
    }

    test "Sentinel ignores a hello message with a NUL byte in an epoch" {
        # The sentinel is not set up for TLS, so it gets the plaintext port.
        set primary_host [srv 0 host]
        set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]
        lassign [start_sentinel $primary_host $primary_port] sentinel config_file

        set sender "127.0.0.1,[find_available_port $::baseport $::portcount],[string repeat a 40]"
        set primary "myprimary,$primary_host,$primary_port"

        $sentinel publish __sentinel__:hello "$sender,5,$primary,0"
        assert_equal [sentinel_saved_epoch $config_file] 5

        # A hello message is split by its length, so a token can hold a NUL
        # byte. Digits followed by a NUL byte and more bytes are not a number.
        set epoch "6\x00x"
        assert_equal [string length $epoch] 3

        $sentinel publish __sentinel__:hello "$sender,$epoch,$primary,0"
        assert_equal [sentinel_saved_epoch $config_file] 5

        $sentinel publish __sentinel__:hello "$sender,5,$primary,$epoch"
        assert_equal [dict get [$sentinel sentinel primary myprimary] config-epoch] 0
    }

    test "Sentinel rejects a NUL byte in an epoch in its config file" {
        # A quoted argument of a config line holds a NUL byte where the line
        # has \x00. The last line is not a sentinel directive, so loading
        # always ends in a config error, and only a refused epoch gives this
        # one.
        set config_file [file join [tmpdir server.sentinel] sentinel.conf]
        write_file $config_file [join [list \
            "sentinel monitor myprimary 127.0.0.1 6379 2" \
            {sentinel current-epoch "6\x00x"} \
            "sentinel no-such-directive"] "\n"]
        catch {exec $::VALKEY_SERVER_BIN $config_file --sentinel} err
        assert_match "*FATAL CONFIG FILE ERROR*Epoch must be a non-negative integer.*" $err
    }
}
