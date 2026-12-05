# Tests of Sentinel that need a single sentinel, which the test starts itself.
# The tests of a group of sentinels are in tests/sentinel.

# Returns the current epoch of a sentinel, as it saves it in its config file.
proc sentinel_current_epoch {client config_file} {
    assert_equal OK [$client sentinel flushconfig]
    if {![regexp -line {^sentinel current-epoch (\d+)$} [read_file $config_file] -> epoch]} {
        fail "No current-epoch in $config_file"
    }
    return $epoch
}

start_server {tags {"sentinel external:skip"}} {
    test "Sentinel ignores a hello message with a negative epoch" {
        set primary_host [srv 0 host]
        # The sentinel is started without TLS, so it needs the plain TCP port.
        if {$::tls} {
            set primary_port [srv 0 pport]
        } else {
            set primary_port [srv 0 port]
        }

        set dir [tmpdir server.sentinel]
        set config_file [file join $dir sentinel.conf]
        set stdout [file join $dir stdout]
        set stderr [file join $dir stderr]
        set port [find_available_port $::baseport $::portcount]
        write_file $config_file [join [list \
            "port $port" \
            "bind 127.0.0.1" \
            "dir $dir" \
            "sentinel monitor myprimary $primary_host $primary_port 2"] "\n"]

        set pid [spawn_server $::VALKEY_SERVER_BIN $config_file $stdout $stderr {--sentinel}]
        test_defer [list kill_server [dict create pid $pid stdout $stdout stderr $stderr]]
        wait_for_condition 500 100 {
            [file_has_pattern $stdout "Sentinel ID is"]
        } else {
            fail "Sentinel did not start: [read_file $stdout] [read_file $stderr]"
        }
        set sentinel [valkey 127.0.0.1 $port 0 0]
        test_defer [list $sentinel close]

        set epoch [sentinel_current_epoch $sentinel $config_file]

        # The fields of a hello message are the sending sentinel's ip, port,
        # run id and current epoch, then the primary's name, ip, port and
        # config epoch. Sentinel's PUBLISH processes the message before it
        # replies, so there is nothing to wait for.
        $sentinel publish __sentinel__:hello \
            "127.0.0.1,31098,0123456789abcdef0123456789abcdef01234567,-1,myprimary,$primary_host,$primary_port,0"

        assert_equal [sentinel_current_epoch $sentinel $config_file] $epoch
    }

    test "Sentinel refuses a config file with an invalid epoch" {
        set config_file [file join [tmpdir server.sentinel] sentinel.conf]
        # In the last one, the config file quotes a NUL byte after the digit.
        foreach directive {
            {current-epoch -1}
            {current-epoch abc}
            {config-epoch myprimary -1}
            {leader-epoch myprimary -1}
            {current-epoch "1\x00junk"}
        } {
            write_file $config_file [join [list \
                "sentinel monitor myprimary 127.0.0.1 6379 2" \
                "sentinel $directive"] "\n"]
            # The sentinel exits while it loads its config file.
            catch {exec $::VALKEY_SERVER_BIN $config_file --sentinel} err
            assert_match "*FATAL CONFIG FILE ERROR*Epoch must be an unsigned integer.*" $err
            # The error shows the line it refused. A backslash is special in
            # a glob pattern, so the line is searched for as it is.
            assert {[string first ">>> 'sentinel $directive'" $err] != -1}
        }
    }

    test "Sentinel ignores a hello message with a NUL byte in its epoch" {
        set primary_host [srv 0 host]
        # The sentinel is started without TLS, so it needs the plain TCP port.
        if {$::tls} {
            set primary_port [srv 0 pport]
        } else {
            set primary_port [srv 0 port]
        }

        set dir [tmpdir server.sentinel]
        set config_file [file join $dir sentinel.conf]
        set stdout [file join $dir stdout]
        set stderr [file join $dir stderr]
        set port [find_available_port $::baseport $::portcount]
        write_file $config_file [join [list \
            "port $port" \
            "bind 127.0.0.1" \
            "dir $dir" \
            "sentinel monitor myprimary $primary_host $primary_port 2"] "\n"]

        set pid [spawn_server $::VALKEY_SERVER_BIN $config_file $stdout $stderr {--sentinel}]
        test_defer [list kill_server [dict create pid $pid stdout $stdout stderr $stderr]]
        wait_for_condition 500 100 {
            [file_has_pattern $stdout "Sentinel ID is"]
        } else {
            fail "Sentinel did not start: [read_file $stdout] [read_file $stderr]"
        }
        set sentinel [valkey 127.0.0.1 $port 0 0]
        test_defer [list $sentinel close]

        set epoch [sentinel_current_epoch $sentinel $config_file]

        # A hello message is binary safe, so its epoch field can hold a NUL
        # byte. Digits, a NUL byte and then other bytes are not a number, even
        # though a C string function stops at the NUL byte and sees digits only.
        set next_epoch [expr {$epoch + 1}]
        set bad_epoch "$next_epoch\x00junk"
        $sentinel publish __sentinel__:hello \
            "127.0.0.1,31098,0123456789abcdef0123456789abcdef01234567,$bad_epoch,myprimary,$primary_host,$primary_port,0"

        assert_equal [sentinel_current_epoch $sentinel $config_file] $epoch
    }
}
